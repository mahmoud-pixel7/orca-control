//! Native modern Windows folder picker (`IFileOpenDialog` / `FOS_PICKFOLDERS`) and
//! multi-source workspace project discovery across Orca Control and installed agents.

use crate::paths;
use crate::prefs;
use crate::sqlite_win::SqliteConn;
use parking_lot::Mutex;
use percent_encoding::percent_decode_str;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;
use std::time::{Duration, Instant, UNIX_EPOCH};

pub const SOURCE_IDS: [&str; 6] = ["app", "orca", "codex", "claude", "opencode", "antigravity"];

// ---------------------------------------------------------------------------
// Native Windows Modern Folder Picker (COM IFileOpenDialog + FOS_PICKFOLDERS)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Copy, Clone)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_FILE_OPEN_DIALOG: Guid = Guid {
    data1: 0xDC1C_5A9C,
    data2: 0xE88A,
    data3: 0x4DDE,
    data4: [0xA5, 0xA1, 0x60, 0xF8, 0x2A, 0x20, 0xAE, 0xF7],
};

const IID_IFILE_DIALOG: Guid = Guid {
    data1: 0x42F8_5136,
    data2: 0xDB7E,
    data3: 0x439C,
    data4: [0x85, 0xF1, 0xE4, 0x07, 0x5D, 0x13, 0x5F, 0xC8],
};

const IID_ISHELL_ITEM: Guid = Guid {
    data1: 0x4382_6D1E,
    data2: 0xE718,
    data3: 0x42EE,
    data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
};

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const COINIT_DISABLE_OLE1DDE: u32 = 0x4;
const CLSCTX_INPROC_SERVER: u32 = 0x1;

const FOS_PICKFOLDERS: u32 = 0x0000_0020;
const FOS_FORCEFILESYSTEM: u32 = 0x0000_0040;
const FOS_PATHMUSTEXIST: u32 = 0x0000_0800;

const SIGDN_FILESYSPATH: u32 = 0x8005_8000;
const HRESULT_ERROR_CANCELLED: i32 = 0x8007_04C7_u32 as i32;
const S_OK: i32 = 0;
const S_FALSE: i32 = 1;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: *const Guid,
        p_unk_outer: *mut c_void,
        dw_cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
    fn CoTaskMemFree(pv: *mut c_void);
}

#[link(name = "shell32")]
extern "system" {
    fn SHCreateItemFromParsingName(
        psz_path: *const u16,
        pbc: *mut c_void,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
}

#[repr(C)]
struct IShellItemVtbl {
    query_interface: unsafe extern "system" fn(*mut IShellItem, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut IShellItem) -> u32,
    release: unsafe extern "system" fn(*mut IShellItem) -> u32,
    bind_to_handler: *const c_void,
    get_parent: *const c_void,
    get_display_name: unsafe extern "system" fn(*mut IShellItem, u32, *mut *mut u16) -> i32,
    get_attributes: *const c_void,
    compare: *const c_void,
}

#[repr(C)]
struct IShellItem {
    vtbl: *const IShellItemVtbl,
}

#[repr(C)]
struct IFileDialogVtbl {
    query_interface: unsafe extern "system" fn(*mut IFileDialog, *const Guid, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut IFileDialog) -> u32,
    release: unsafe extern "system" fn(*mut IFileDialog) -> u32,
    show: unsafe extern "system" fn(*mut IFileDialog, isize) -> i32,
    set_file_types: *const c_void,
    set_file_type_index: *const c_void,
    get_file_type_index: *const c_void,
    advise: *const c_void,
    unadvise: *const c_void,
    set_options: unsafe extern "system" fn(*mut IFileDialog, u32) -> i32,
    get_options: unsafe extern "system" fn(*mut IFileDialog, *mut u32) -> i32,
    set_default_folder: unsafe extern "system" fn(*mut IFileDialog, *mut IShellItem) -> i32,
    set_folder: unsafe extern "system" fn(*mut IFileDialog, *mut IShellItem) -> i32,
    get_folder: *const c_void,
    get_current_selection: *const c_void,
    set_file_name: *const c_void,
    get_file_name: *const c_void,
    set_title: unsafe extern "system" fn(*mut IFileDialog, *const u16) -> i32,
    set_ok_button_label: unsafe extern "system" fn(*mut IFileDialog, *const u16) -> i32,
    set_file_name_label: *const c_void,
    get_result: unsafe extern "system" fn(*mut IFileDialog, *mut *mut IShellItem) -> i32,
}

#[repr(C)]
struct IFileDialog {
    vtbl: *const IFileDialogVtbl,
}

struct ComApartment {
    uninit: bool,
}

impl ComApartment {
    fn init_sta() -> Result<Self, String> {
        let hr = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { uninit: true })
        } else {
            Err(format!("COM initialization failed (0x{:08X})", hr as u32))
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.uninit {
            unsafe { CoUninitialize() };
        }
    }
}

struct FileDialogGuard(*mut IFileDialog);
impl Drop for FileDialogGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ((*(*self.0).vtbl).release)(self.0) };
        }
    }
}

struct ShellItemGuard(*mut IShellItem);
impl Drop for ShellItemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { ((*(*self.0).vtbl).release)(self.0) };
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn resolve_existing_start_dir(initial: Option<&str>) -> PathBuf {
    if let Some(raw) = initial.map(str::trim).filter(|s| !s.is_empty()) {
        let mut p = paths::expand_workspace_path(raw);
        for _ in 0..8 {
            if p.is_dir() {
                return paths::clean_windows_path(&p);
            }
            match p.parent() {
                Some(parent) if parent != p => p = parent.to_path_buf(),
                _ => break,
            }
        }
    }
    paths::clean_windows_path(&paths::home_dir())
}

fn pick_folder_com_sync(owner_hwnd: isize, initial: Option<String>, title: String) -> Result<Option<String>, String> {
    let _com = ComApartment::init_sta()?;

    let mut raw_dlg: *mut c_void = ptr::null_mut();
    let hr = unsafe {
        CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IFILE_DIALOG,
            &mut raw_dlg,
        )
    };
    if hr < 0 || raw_dlg.is_null() {
        return Err(format!("Could not create folder dialog (0x{:08X})", hr as u32));
    }
    let dlg = FileDialogGuard(raw_dlg as *mut IFileDialog);

    unsafe {
        let vtbl = &*(*dlg.0).vtbl;
        let mut opts: u32 = 0;
        let _ = (vtbl.get_options)(dlg.0, &mut opts);
        let hr_opt = (vtbl.set_options)(
            dlg.0,
            opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
        );
        if hr_opt < 0 {
            return Err(format!("Could not configure folder dialog (0x{:08X})", hr_opt as u32));
        }

        let wide_title = to_wide_null(&title);
        let _ = (vtbl.set_title)(dlg.0, wide_title.as_ptr());

        let start_dir = resolve_existing_start_dir(initial.as_deref());
        let wide_dir = to_wide_null(&start_dir.to_string_lossy());
        let mut raw_init: *mut c_void = ptr::null_mut();
        if SHCreateItemFromParsingName(
            wide_dir.as_ptr(),
            ptr::null_mut(),
            &IID_ISHELL_ITEM,
            &mut raw_init,
        ) >= 0
            && !raw_init.is_null()
        {
            let init_item = ShellItemGuard(raw_init as *mut IShellItem);
            let _ = (vtbl.set_folder)(dlg.0, init_item.0);
        }

        let hr_show = (vtbl.show)(dlg.0, owner_hwnd);
        if hr_show == HRESULT_ERROR_CANCELLED {
            return Ok(None);
        }
        if hr_show < 0 {
            return Err(format!("Folder dialog failed (0x{:08X})", hr_show as u32));
        }

        let mut raw_res: *mut IShellItem = ptr::null_mut();
        let hr_res = (vtbl.get_result)(dlg.0, &mut raw_res);
        if hr_res < 0 || raw_res.is_null() {
            return Ok(None);
        }
        let res_item = ShellItemGuard(raw_res);

        let mut pwstr: *mut u16 = ptr::null_mut();
        let hr_name = ((*(*res_item.0).vtbl).get_display_name)(
            res_item.0,
            SIGDN_FILESYSPATH,
            &mut pwstr,
        );
        if hr_name < 0 || pwstr.is_null() {
            return Err(format!("Could not read selected folder path (0x{:08X})", hr_name as u32));
        }

        let mut len = 0usize;
        while *pwstr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(pwstr, len);
        let picked = std::ffi::OsString::from_wide(slice)
            .to_string_lossy()
            .to_string();
        CoTaskMemFree(pwstr as *mut c_void);

        let clean = paths::clean_windows_path(Path::new(&picked))
            .to_string_lossy()
            .to_string();
        if clean.is_empty() {
            Ok(None)
        } else {
            Ok(Some(clean))
        }
    }
}

/// Opens the native modern Windows File Explorer folder picker (same `IFileOpenDialog` used by
/// Orca, Codex, Claude, OpenCode, and Antigravity) on a dedicated STA thread.
pub fn pick_folder_native(owner_hwnd: isize, initial: Option<String>) -> Result<Option<String>, String> {
    let lang = prefs::get_prefs().lang;
    let title = if lang == "ar" {
        "اختار فولدر المشروع".to_string()
    } else {
        "Select project folder".to_string()
    };

    let handle = std::thread::Builder::new()
        .name("folder-picker-sta".to_string())
        .spawn(move || pick_folder_com_sync(owner_hwnd, initial, title))
        .map_err(|e| e.to_string())?;

    let result = handle
        .join()
        .map_err(|_| "Folder picker thread panicked".to_string())??;

    if let Some(ref chosen) = result {
        prefs::remember_workspace(chosen);
    }
    Ok(result)
}

// ---------------------------------------------------------------------------
// Path Cleaning, Display Formatting & Junk Filtering
// ---------------------------------------------------------------------------

pub fn decode_workspace_path_raw(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if text.is_empty() {
        return String::new();
    }
    if text.to_ascii_lowercase().starts_with("file://") {
        let stripped = text
            .trim_start_matches("file://")
            .trim_start_matches("FILE://");
        let decoded = percent_decode_str(stripped).decode_utf8_lossy().to_string();
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
            text = decoded[1..].to_string();
        } else {
            text = decoded;
        }
    }
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        text = rest.to_string();
    }
    text = text.replace('/', "\\");
    if text.len() > 3 {
        text = text.trim_end_matches('\\').to_string();
    }
    // Upper-case drive letter consistently (`c:\...` -> `C:\...`)
    let bytes = text.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_lowercase() && bytes[1] == b':' {
        let mut chars = text.chars();
        if let Some(first) = chars.next() {
            text = format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
        }
    }
    text
}

fn canonical_existing_dir(raw: &str) -> Option<String> {
    let decoded = decode_workspace_path_raw(raw);
    if decoded.is_empty() {
        return None;
    }
    let p = paths::expand_workspace_path(&decoded);
    if !p.is_dir() {
        return None;
    }
    let clean = paths::clean_windows_path(&p).to_string_lossy().to_string();
    (!clean.is_empty()).then_some(clean)
}

/// Filters out internal temp/scratch/config/system directories when auto-discovering projects
/// from agent databases so only real user workspaces appear.
pub fn is_internal_or_junk_path(path_str: &str) -> bool {
    let clean = decode_workspace_path_raw(path_str);
    if clean.is_empty() {
        return true;
    }
    let low = clean.to_ascii_lowercase();

    // Bare drive root or root slash (`C:\`, `D:\`, `\`)
    if low == "\\" || (low.len() <= 3 && low.as_bytes().get(1) == Some(&b':')) {
        return true;
    }

    // Windows / Program system paths
    if low.contains(":\\windows")
        || low.contains(":\\program files")
        || low.contains(":\\programdata")
        || low.contains(":\\$recycle.bin")
    {
        return true;
    }

    // Temp, scratchpads, and internal agent app-data / dot-config folders
    const BLOCKED_SEGMENTS: [&str; 16] = [
        "\\appdata\\local\\temp",
        "\\appdata\\local\\claude-data",
        "\\appdata\\local\\orcacontrol",
        "\\appdata\\local\\programs\\",
        "\\appdata\\roaming\\orca",
        "\\appdata\\roaming\\antigravity",
        "\\appdata\\roaming\\rune-opencode",
        "\\appdata\\roaming\\claude",
        "\\.gemini\\antigravity",
        "\\.codex",
        "\\.claude",
        "\\.config\\opencode",
        "\\.local\\share\\opencode",
        "\\scratch-workspaces\\",
        "\\chat-scratch\\",
        "\\scratchpad\\",
    ];
    for seg in BLOCKED_SEGMENTS {
        if low.contains(seg) {
            return true;
        }
    }

    false
}

pub fn format_parent_label(path_str: &str) -> String {
    let p = Path::new(path_str);
    let home = paths::clean_windows_path(&paths::home_dir());
    let home_s = home.to_string_lossy().to_string();
    if path_str.eq_ignore_ascii_case(&home_s) {
        return path_str.to_string();
    }
    let Some(parent) = p.parent() else {
        return String::new();
    };
    let parent_s = parent.to_string_lossy().to_string();
    if parent_s.eq_ignore_ascii_case(&home_s) {
        return "~".to_string();
    }
    let home_prefix = format!("{}\\", home_s.trim_end_matches('\\'));
    if parent_s.len() > home_prefix.len()
        && parent_s[..home_prefix.len()].eq_ignore_ascii_case(&home_prefix)
    {
        return format!("~\\{}", &parent_s[home_prefix.len()..]);
    }
    parent_s
}

// ---------------------------------------------------------------------------
// Per-Agent Workspace Memory Readers (strictly read-only!)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct WorkspaceRecord {
    path: String,
    sources: Vec<String>,
    source_times: HashMap<String, i64>,
    last_used_at: i64,
    app_rank: Option<usize>,
}

struct WorkspaceCollector {
    by_key: HashMap<String, WorkspaceRecord>,
}

impl WorkspaceCollector {
    fn new() -> Self {
        Self {
            by_key: HashMap::new(),
        }
    }

    fn add(&mut self, raw_path: &str, source: &str, timestamp_ms: i64, allow_internal: bool, app_rank: Option<usize>) {
        if !allow_internal && is_internal_or_junk_path(raw_path) {
            return;
        }
        let Some(clean) = canonical_existing_dir(raw_path) else {
            return;
        };
        if !allow_internal && is_internal_or_junk_path(&clean) {
            return;
        }
        let key = clean.to_ascii_lowercase();
        let entry = self.by_key.entry(key).or_insert_with(|| WorkspaceRecord {
            path: clean,
            sources: Vec::new(),
            source_times: HashMap::new(),
            last_used_at: 0,
            app_rank: None,
        });
        if !entry.sources.iter().any(|s| s == source) {
            entry.sources.push(source.to_string());
        }
        let prev = entry.source_times.get(source).copied().unwrap_or(0);
        if timestamp_ms > prev {
            entry.source_times.insert(source.to_string(), timestamp_ms);
        }
        if timestamp_ms > entry.last_used_at {
            entry.last_used_at = timestamp_ms;
        }
        if let Some(r) = app_rank {
            entry.app_rank = Some(entry.app_rank.map_or(r, |old| old.min(r)));
        }
    }
}

fn file_mtime_ms(path: &Path) -> i64 {
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn parse_rfc3339_ms(raw: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(raw.trim())
        .ok()
        .map(|d| d.timestamp_millis())
        .unwrap_or(0)
}

fn collect_app_workspaces(col: &mut WorkspaceCollector, p: &prefs::UserPrefs) {
    let ts_lookup: HashMap<String, i64> = p
        .workspace_timestamps
        .iter()
        .map(|(k, v)| (decode_workspace_path_raw(k).to_ascii_lowercase(), *v))
        .collect();

    let base_fallback = chrono::Utc::now().timestamp_millis();
    for (idx, ws) in p.recent_workspaces.iter().enumerate() {
        let key = decode_workspace_path_raw(ws).to_ascii_lowercase();
        let ts = ts_lookup
            .get(&key)
            .copied()
            .filter(|&v| v > 0)
            .unwrap_or_else(|| base_fallback.saturating_sub((idx as i64 + 1) * 1_000));
        col.add(ws, "app", ts, true, Some(idx));
    }
    if let Some(ref last) = p.last_workspace {
        if !last.trim().is_empty() {
            let key = decode_workspace_path_raw(last).to_ascii_lowercase();
            let ts = ts_lookup.get(&key).copied().unwrap_or(base_fallback);
            col.add(last, "app", ts, true, Some(0));
        }
    }
}

fn skip_external_agent_stores() -> bool {
    cfg!(test) && std::env::var_os("ORCA_LIVE_WS_SCAN").is_none()
}

fn collect_orca_workspaces(col: &mut WorkspaceCollector) {
    if skip_external_agent_stores() {
        return;
    }
    // 1. Orca profile-state.db (`repos` + `worktreeMeta` lastActivityAt)
    let profile_db = paths::orca_profile_db();
    if let Ok(con) = SqliteConn::open_readonly(&profile_db) {
        let mut activity_by_path: HashMap<String, i64> = HashMap::new();
        if let Ok(rows) = con.query(
            "select part_key, payload from profile_state_document_parts where domain = 'worktreeMeta'",
            &[],
        ) {
            for r in rows {
                let pkey = r.first().and_then(|v| v.as_str()).unwrap_or("");
                let payload = r.get(1).and_then(|v| v.as_str()).unwrap_or("");
                let Some(path_part) = serde_json::from_str::<Value>(pkey)
                    .ok()
                    .and_then(|v| v.as_array()?.first()?.as_str().map(str::to_string))
                    .and_then(|s| s.split_once("::").map(|(_, rhs)| rhs.to_string()))
                else {
                    continue;
                };
                let act = serde_json::from_str::<Value>(payload)
                    .ok()
                    .and_then(|v| v.get("lastActivityAt").and_then(|x| x.as_i64()))
                    .unwrap_or(0);
                let norm = decode_workspace_path_raw(&path_part).to_ascii_lowercase();
                if act > activity_by_path.get(&norm).copied().unwrap_or(0) {
                    activity_by_path.insert(norm, act);
                }
            }
        }
        if let Ok(rows) = con.query(
            "select payload from profile_state_documents where domain = 'repos' limit 1",
            &[],
        ) {
            if let Some(payload) = rows.first().and_then(|r| r.first()).and_then(|v| v.as_str()) {
                if let Ok(Value::Array(repos)) = serde_json::from_str::<Value>(payload) {
                    for repo in repos {
                        let Some(path) = repo.get("path").and_then(|v| v.as_str()) else {
                            continue;
                        };
                        let added = repo.get("addedAt").and_then(|v| v.as_i64()).unwrap_or(0);
                        let norm = decode_workspace_path_raw(path).to_ascii_lowercase();
                        let ts = activity_by_path.get(&norm).copied().unwrap_or(0).max(added);
                        col.add(path, "orca", ts, false, None);
                    }
                }
            }
        }
    }

    // 2. Orca agent-session-domain.db (`journal_chat_state`)
    let session_db = paths::orca_session_db();
    if let Ok(con) = SqliteConn::open_readonly(&session_db) {
        if let Ok(rows) = con.query(
            "select workspace_id, max(last_activity_at) from journal_chat_state where workspace_id != '' group by workspace_id order by 2 desc limit 60",
            &[],
        ) {
            for r in rows {
                let ws_id = r.first().and_then(|v| v.as_str()).unwrap_or("");
                let ts = r.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
                let path = ws_id.split_once("::").map(|(_, rhs)| rhs).unwrap_or(ws_id);
                col.add(path, "orca", ts, false, None);
            }
        }
    }
}

fn collect_codex_workspaces(col: &mut WorkspaceCollector) {
    if skip_external_agent_stores() {
        return;
    }
    // 1. Codex state_5.sqlite (`projects` + `project_roots` + active `threads`)
    if let Some(db) = paths::codex_state_db() {
        if let Ok(con) = SqliteConn::open_readonly(&db) {
            if let Ok(rows) = con.query(
                "select pr.path, coalesce(p.updated_at_ms, p.created_at_ms, 0) \
                 from projects p join project_roots pr on p.id = pr.project_id \
                 order by p.position asc, p.updated_at_ms desc limit 80",
                &[],
            ) {
                for r in rows {
                    let path = r.first().and_then(|v| v.as_str()).unwrap_or("");
                    let ts = r.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
                    col.add(path, "codex", ts, false, None);
                }
            }
            if let Ok(rows) = con.query(
                "select cwd, max(coalesce(updated_at_ms, updated_at * 1000, 0)) \
                 from threads \
                 where archived = 0 and cwd != '' and (agent_role is null or agent_role = '') \
                 group by cwd order by 2 desc limit 60",
                &[],
            ) {
                for r in rows {
                    let path = r.first().and_then(|v| v.as_str()).unwrap_or("");
                    let ts = r.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
                    col.add(path, "codex", ts, false, None);
                }
            }
        }
    }

    // 2. Codex `.codex-global-state.json`
    let gs_path = paths::codex_global_state_file();
    if let Ok(raw) = std::fs::read_to_string(&gs_path) {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw) {
            if let Some(Value::Object(lp)) = map.get("local-projects") {
                for proj in lp.values() {
                    let ts = proj
                        .get("updatedAt")
                        .or_else(|| proj.get("createdAt"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0);
                    if let Some(roots) = proj.get("rootPaths").and_then(|v| v.as_array()) {
                        for r in roots {
                            if let Some(p) = r.as_str() {
                                col.add(p, "codex", ts, false, None);
                            }
                        }
                    }
                }
            }
            for (k, v) in &map {
                if k.contains("saved-workspace-roots") || k.contains("active-workspace-roots") {
                    if let Some(arr) = v.as_array() {
                        for (idx, item) in arr.iter().enumerate() {
                            if let Some(p) = item.as_str() {
                                // Low baseline timestamp preserves saved order without overriding real timestamps
                                col.add(p, "codex", 10_000_i64.saturating_sub(idx as i64), false, None);
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Codex `config.toml` `[projects.'...']`
    let cfg_path = paths::codex_config_file();
    if let Ok(text) = std::fs::read_to_string(&cfg_path) {
        for line in text.lines() {
            let trimmed = line.trim();
            let Some(rest) = trimmed.strip_prefix("[projects.") else {
                continue;
            };
            let Some(inner) = rest.strip_suffix(']') else {
                continue;
            };
            let unquoted = if inner.starts_with('\'') && inner.ends_with('\'') && inner.len() >= 2 {
                inner[1..inner.len() - 1].to_string()
            } else if inner.starts_with('"') && inner.ends_with('"') && inner.len() >= 2 {
                inner[1..inner.len() - 1].replace("\\\\", "\\")
            } else {
                continue;
            };
            col.add(&unquoted, "codex", 1, false, None);
        }
    }
}

fn collect_claude_workspaces(col: &mut WorkspaceCollector) {
    if skip_external_agent_stores() {
        return;
    }
    // 1. Recent Claude session `.jsonl` files under `~/.claude/projects` (extract exact `cwd` + file mtime)
    let pdir = paths::claude_projects_dir();
    if let Ok(dirs) = std::fs::read_dir(&pdir) {
        let mut files: Vec<(i64, PathBuf)> = Vec::new();
        for entry in dirs.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if let Ok(inner) = std::fs::read_dir(&path) {
                for f in inner.flatten() {
                    let fp = f.path();
                    let name = f.file_name().to_string_lossy().to_string();
                    if name.ends_with(".jsonl") && !name.starts_with("agent-") && fp.is_file() {
                        files.push((file_mtime_ms(&fp), fp));
                    }
                }
            }
        }
        files.sort_by(|a, b| b.0.cmp(&a.0));
        let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
        for (mt, fp) in files.into_iter().take(120) {
            if let Some(parent) = fp.parent() {
                if !seen_dirs.insert(parent.to_path_buf()) {
                    continue;
                }
            }
            if let Ok(file) = File::open(&fp) {
                let reader = BufReader::new(file);
                for line in reader.lines().take(20).flatten() {
                    if !line.contains("\"cwd\"") {
                        continue;
                    }
                    if let Ok(obj) = serde_json::from_str::<Value>(line.trim()) {
                        if let Some(cwd) = obj.get("cwd").and_then(|v| v.as_str()) {
                            col.add(cwd, "claude", mt, false, None);
                            break;
                        }
                    }
                }
            }
        }
    }

    // 2. Claude Desktop `ccd-session-presets.json`
    for preset_file in paths::claude_session_preset_files() {
        if let Ok(raw) = std::fs::read_to_string(&preset_file) {
            if let Ok(obj) = serde_json::from_str::<Value>(&raw) {
                if let Some(by_acc) = obj.get("byAccount").and_then(|v| v.as_object()) {
                    for acc in by_acc.values() {
                        if let Some(presets) = acc.get("presets").and_then(|v| v.as_array()) {
                            for pr in presets {
                                let ts = pr
                                    .get("lastUsedAt")
                                    .or_else(|| pr.get("createdAt"))
                                    .and_then(|v| v.as_i64())
                                    .unwrap_or(0);
                                if let Some(cwd) = pr.pointer("/target/cwd").and_then(|v| v.as_str()) {
                                    col.add(cwd, "claude", ts, false, None);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. `~/.claude.json` `projects` keys
    let cj = paths::claude_config_file();
    if let Ok(raw) = std::fs::read_to_string(&cj) {
        if let Ok(obj) = serde_json::from_str::<Value>(&raw) {
            if let Some(projs) = obj.get("projects").and_then(|v| v.as_object()) {
                for key in projs.keys() {
                    col.add(key, "claude", 1, false, None);
                }
            }
        }
    }
}

fn collect_opencode_workspaces(col: &mut WorkspaceCollector) {
    if skip_external_agent_stores() {
        return;
    }
    // 1. OpenCode Desktop live state (`rune.launch.list`)
    if let Some(desk_db) = paths::opencode_desktop_state_db() {
        if let Ok(con) = SqliteConn::open_readonly(&desk_db) {
            if let Ok(rows) = con.query(
                "select value from state where key = 'rune.launch.list' limit 1",
                &[],
            ) {
                if let Some(raw) = rows.first().and_then(|r| r.first()).and_then(|v| v.as_str()) {
                    if let Ok(obj) = serde_json::from_str::<Value>(raw) {
                        if let Some(projs) = obj.get("projects").and_then(|v| v.as_array()) {
                            for pr in projs {
                                let Some(wt) = pr.get("worktree").and_then(|v| v.as_str()) else {
                                    continue;
                                };
                                let ts = pr
                                    .pointer("/time/active")
                                    .or_else(|| pr.pointer("/time/updated"))
                                    .and_then(|v| v.as_i64())
                                    .unwrap_or(0);
                                col.add(wt, "opencode", ts, false, None);
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. OpenCode CLI/shared SQLite (`opencode.db` `project` table)
    let oc_db = paths::opencode_db();
    if let Ok(con) = SqliteConn::open_readonly(&oc_db) {
        if let Ok(rows) = con.query(
            "select worktree, coalesce(time_active, time_updated, time_created, 0) \
             from project where time_archived is null and worktree != '/' \
             order by 2 desc limit 60",
            &[],
        ) {
            for r in rows {
                let wt = r.first().and_then(|v| v.as_str()).unwrap_or("");
                let ts = r.get(1).and_then(|v| v.as_i64()).unwrap_or(0);
                col.add(wt, "opencode", ts, false, None);
            }
        }
    }
}

fn collect_antigravity_workspaces(col: &mut WorkspaceCollector) {
    if skip_external_agent_stores() {
        return;
    }
    // 1. Antigravity `conversation_summaries.db`
    let ag_db = paths::antigravity_db();
    if let Ok(con) = SqliteConn::open_readonly(&ag_db) {
        if let Ok(rows) = con.query(
            "select workspace_uris, max(last_modified_time) \
             from conversation_summaries \
             where workspace_uris != '' \
             group by workspace_uris order by 2 desc limit 50",
            &[],
        ) {
            for r in rows {
                let uris = r.first().and_then(|v| v.as_str()).unwrap_or("");
                let ts = parse_rfc3339_ms(r.get(1).and_then(|v| v.as_str()).unwrap_or(""));
                if let Ok(Value::Array(arr)) = serde_json::from_str::<Value>(uris) {
                    for u in arr {
                        if let Some(s) = u.as_str() {
                            col.add(s, "antigravity", ts, false, None);
                        }
                    }
                }
            }
        }
    }

    // 2. Antigravity IDE `state.vscdb` (`history.recentlyOpenedPathsList`)
    let vscdb = paths::antigravity_vscdb();
    if let Ok(con) = SqliteConn::open_readonly(&vscdb) {
        if let Ok(rows) = con.query(
            "select value from ItemTable where key = 'history.recentlyOpenedPathsList' limit 1",
            &[],
        ) {
            if let Some(raw) = rows.first().and_then(|r| r.first()).and_then(|v| v.as_str()) {
                if let Ok(obj) = serde_json::from_str::<Value>(raw) {
                    if let Some(entries) = obj.get("entries").and_then(|v| v.as_array()) {
                        for (idx, ent) in entries.iter().enumerate() {
                            if let Some(uri) = ent.get("folderUri").and_then(|v| v.as_str()) {
                                col.add(
                                    uri,
                                    "antigravity",
                                    10_000_i64.saturating_sub(idx as i64),
                                    false,
                                    None,
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Public API + Short TTL Cache
// ---------------------------------------------------------------------------

static CACHE: OnceLock<Mutex<Option<(Instant, Value)>>> = OnceLock::new();

fn cache() -> &'static Mutex<Option<(Instant, Value)>> {
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_cache() {
    *cache().lock() = None;
}

pub fn list_workspaces(force: bool) -> Value {
    if !force {
        if let Some((at, ref val)) = *cache().lock() {
            if at.elapsed() < Duration::from_secs(12) {
                return val.clone();
            }
        }
    }
    let val = build_workspaces_payload(&prefs::get_prefs());
    *cache().lock() = Some((Instant::now(), val.clone()));
    val
}

fn build_workspaces_payload(p: &prefs::UserPrefs) -> Value {
    let mut col = WorkspaceCollector::new();
    collect_app_workspaces(&mut col, p);
    collect_orca_workspaces(&mut col);
    collect_codex_workspaces(&mut col);
    collect_claude_workspaces(&mut col);
    collect_opencode_workspaces(&mut col);
    collect_antigravity_workspaces(&mut col);

    let hidden_set: HashSet<String> = p
        .hidden_workspaces
        .iter()
        .map(|w| {
            canonical_existing_dir(w)
                .unwrap_or_else(|| decode_workspace_path_raw(w))
                .to_ascii_lowercase()
        })
        .filter(|s| !s.is_empty())
        .collect();

    let mut source_counts: HashMap<&str, usize> = SOURCE_IDS.iter().map(|&id| (id, 0)).collect();
    let mut items: Vec<WorkspaceRecord> = col
        .by_key
        .into_iter()
        .filter(|(k, _)| !hidden_set.contains(k))
        .map(|(_, rec)| rec)
        .collect();

    for rec in &items {
        for s in &rec.sources {
            if let Some(c) = source_counts.get_mut(s.as_str()) {
                *c += 1;
            }
        }
    }

    items.sort_by(|a, b| {
        b.last_used_at
            .cmp(&a.last_used_at)
            .then_with(|| a.app_rank.unwrap_or(usize::MAX).cmp(&b.app_rank.unwrap_or(usize::MAX)))
            .then_with(|| a.path.to_ascii_lowercase().cmp(&b.path.to_ascii_lowercase()))
    });

    let items_json: Vec<Value> = items
        .into_iter()
        .map(|rec| {
            let name = paths::path_label(&rec.path);
            let parent = format_parent_label(&rec.path);
            json!({
                "path": rec.path,
                "name": name,
                "parent": parent,
                "sources": rec.sources,
                "sourceTimes": rec.source_times,
                "lastUsedAt": rec.last_used_at,
                "appRank": rec.app_rank,
            })
        })
        .collect();

    let sources_json: Vec<Value> = SOURCE_IDS
        .iter()
        .map(|&id| {
            json!({
                "id": id,
                "count": source_counts.get(id).copied().unwrap_or(0),
            })
        })
        .collect();

    let mut hidden_seen = HashSet::new();
    let hidden_json: Vec<Value> = p
        .hidden_workspaces
        .iter()
        .filter_map(|raw| {
            let clean = canonical_existing_dir(raw)?;
            let key = clean.to_ascii_lowercase();
            if !hidden_seen.insert(key) {
                return None;
            }
            Some(json!({
                "path": clean,
                "name": paths::path_label(&clean),
                "parent": format_parent_label(&clean),
            }))
        })
        .collect();

    let current = p
        .last_workspace
        .as_deref()
        .and_then(canonical_existing_dir)
        .unwrap_or_else(|| paths::clean_windows_path(&paths::home_dir()).to_string_lossy().to_string());

    json!({
        "current": current,
        "home": paths::clean_windows_path(&paths::home_dir()).to_string_lossy().to_string(),
        "sourceMode": p.workspace_source_mode,
        "sourceAgents": p.workspace_source_agents,
        "sources": sources_json,
        "items": items_json,
        "hidden": hidden_json,
    })
}

/// Returns filtered recent existing workspaces (respecting hidden list) for legacy callers.
pub fn visible_recent_workspaces() -> Vec<String> {
    let p = prefs::get_prefs();
    let hidden: HashSet<String> = p
        .hidden_workspaces
        .iter()
        .map(|w| decode_workspace_path_raw(w).to_ascii_lowercase())
        .collect();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in &p.recent_workspaces {
        let Some(clean) = canonical_existing_dir(raw) else {
            continue;
        };
        let key = clean.to_ascii_lowercase();
        if hidden.contains(&key) || !seen.insert(key) {
            continue;
        }
        out.push(clean);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_uris_verbatim_prefixes_and_slashes() {
        assert_eq!(
            decode_workspace_path_raw("file:///c%3A/Users/Mahmoud/Downloads/My%20Project"),
            r"C:\Users\Mahmoud\Downloads\My Project"
        );
        assert_eq!(
            decode_workspace_path_raw(r"\\?\C:\Users\Mahmoud\Downloads\Orca\"),
            r"C:\Users\Mahmoud\Downloads\Orca"
        );
        assert_eq!(
            decode_workspace_path_raw("c:/Users/Mahmoud/Downloads/Pake/"),
            r"C:\Users\Mahmoud\Downloads\Pake"
        );
    }

    #[test]
    fn filters_internal_scratch_temp_and_system_paths_but_keeps_user_projects() {
        assert!(is_internal_or_junk_path(r"C:\"));
        assert!(is_internal_or_junk_path("/"));
        assert!(is_internal_or_junk_path(r"C:\Windows\System32"));
        assert!(is_internal_or_junk_path(r"C:\Users\Mahmoud\AppData\Local\Temp\rh-pics"));
        assert!(is_internal_or_junk_path(
            r"C:\Users\Mahmoud\AppData\Local\Claude-Data\claude_abc\scratch-workspaces\x\y"
        ));
        assert!(is_internal_or_junk_path(r"C:\Users\Mahmoud\AppData\Local\OrcaControl"));
        assert!(is_internal_or_junk_path(r"C:\Users\Mahmoud\AppData\Roaming\orca\chat-scratch\123"));
        assert!(is_internal_or_junk_path(r"C:\Users\Mahmoud\.gemini\antigravity\playground\abc"));
        assert!(is_internal_or_junk_path(r"C:\Users\Mahmoud\.config\opencode"));
        assert!(is_internal_or_junk_path(r"C:\Users\Mahmoud\.codex"));

        assert!(!is_internal_or_junk_path(r"C:\Users\Mahmoud\Downloads\Not-Fake-Game"));
        assert!(!is_internal_or_junk_path(r"C:\Users\Mahmoud\Downloads\Projects To Be Contiued\Orca"));
        assert!(!is_internal_or_junk_path(r"C:\Users\Mahmoud"));
    }

    #[test]
    fn hide_and_unhide_filter_without_deleting_files_on_disk() {
        let tmp = std::env::temp_dir().join(format!("orca-ws-test-{}", std::process::id()));
        let dir_a = tmp.join("ProjectAlpha");
        let dir_b = tmp.join("ProjectBeta");
        std::fs::create_dir_all(&dir_a).unwrap();
        std::fs::create_dir_all(&dir_b).unwrap();

        let a_str = paths::clean_windows_path(&dir_a).to_string_lossy().to_string();
        let b_str = paths::clean_windows_path(&dir_b).to_string_lossy().to_string();

        prefs::remember_workspace(&a_str);
        prefs::remember_workspace(&b_str);

        let before = list_workspaces(true);
        let paths_before: Vec<String> = before["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v["path"].as_str().map(str::to_string))
            .collect();
        assert!(paths_before.iter().any(|p| p.eq_ignore_ascii_case(&a_str)));
        assert!(paths_before.iter().any(|p| p.eq_ignore_ascii_case(&b_str)));

        // Hide ProjectAlpha: disappears from list, stays untouched on disk
        prefs::hide_workspace(&a_str).unwrap();
        assert!(dir_a.is_dir(), "hiding must never delete files on disk");

        let after_hide = list_workspaces(true);
        let paths_after: Vec<String> = after_hide["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|v| v["path"].as_str().map(str::to_string))
            .collect();
        assert!(!paths_after.iter().any(|p| p.eq_ignore_ascii_case(&a_str)));
        assert!(paths_after.iter().any(|p| p.eq_ignore_ascii_case(&b_str)));
        assert!(after_hide["hidden"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["path"].as_str().unwrap_or("").eq_ignore_ascii_case(&a_str)));

        // Unhide restores it directly back to the list without re-adding
        prefs::unhide_workspace(&a_str).unwrap();
        let restored = list_workspaces(true);
        assert!(restored["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["path"].as_str().unwrap_or("").eq_ignore_ascii_case(&a_str)));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn com_ifile_open_dialog_instantiates_and_configures_pickfolders_cleanly() {
        let handle = std::thread::spawn(|| -> Result<(), String> {
            let _com = ComApartment::init_sta()?;
            let mut raw_dlg: *mut c_void = ptr::null_mut();
            let hr = unsafe {
                CoCreateInstance(
                    &CLSID_FILE_OPEN_DIALOG,
                    ptr::null_mut(),
                    CLSCTX_INPROC_SERVER,
                    &IID_IFILE_DIALOG,
                    &mut raw_dlg,
                )
            };
            if hr < 0 || raw_dlg.is_null() {
                return Err(format!("CoCreateInstance failed: 0x{:08X}", hr as u32));
            }
            let dlg = FileDialogGuard(raw_dlg as *mut IFileDialog);
            unsafe {
                let vtbl = &*(*dlg.0).vtbl;
                let mut opts: u32 = 0;
                assert!((vtbl.get_options)(dlg.0, &mut opts) >= 0);
                assert!(
                    (vtbl.set_options)(
                        dlg.0,
                        opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST
                    ) >= 0
                );
                let mut after: u32 = 0;
                assert!((vtbl.get_options)(dlg.0, &mut after) >= 0);
                assert_ne!(after & FOS_PICKFOLDERS, 0);
            }
            Ok(())
        });
        handle.join().unwrap().unwrap();
    }

    #[test]
    #[ignore]
    fn live_workspace_discovery_report() {
        let val = list_workspaces(true);
        println!("Sources: {}", val["sources"]);
        let items = val["items"].as_array().unwrap();
        println!("Total unique existing projects: {}", items.len());
        for it in items.iter().take(25) {
            println!(
                "  {} | {} | sources={}",
                it["name"].as_str().unwrap_or(""),
                it["parent"].as_str().unwrap_or(""),
                it["sources"]
            );
        }
    }
}
