//! Unified native Windows notifications for Orca Control.
//!
//! Portable Windows executables do not go through an installer, so their AppUserModelID is not
//! registered in Windows unless the app registers it for the current user. Without that
//! registration, Windows accepts toast calls into its log but silently suppresses the on-screen
//! banner. This module registers the AppUserModelID (registry + Start Menu shortcut), checks
//! Windows notification readiness, tracks the currently open chat so notifications are only
//! suppressed for the exact chat being viewed, and deduplicates finished-turn alerts.

use crate::orca_rpc::{now_ms, CREATE_NO_WINDOW};
use crate::paths;
use crate::prefs;
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use tauri::{AppHandle, Emitter, Manager};
use tauri_winrt_notification::{Duration as ToastDuration, Sound, Toast};
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, REG_DWORD, REG_SZ,
};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, SetCurrentProcessExplicitAppUserModelID,
    QUNS_ACCEPTS_NOTIFICATIONS,
};

pub const APP_ID: &str = "io.github.mahmoudpixel7.orcacontrol";
pub const DISPLAY_NAME: &str = "Orca Control";
const BUNDLED_ICON: &[u8] = include_bytes!("../icons/icon.ico");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedChat {
    pub agent: String,
    pub title: String,
    /// Client message ID of the primary turn we started, so the watcher binds strictly to that turn
    /// rather than an earlier completed reply.
    pub message_id: Option<String>,
    /// Follow-up `(message_id, sent_at_ms)` sent while this chat was already working.
    pub joined_messages: Vec<(String, i64)>,
    pub started_at: i64,
    pub retries: u8,
}

pub const MAX_SEND_RETRIES: u8 = 3;

static REGISTERED: OnceLock<()> = OnceLock::new();
static APP_HANDLE: OnceLock<Mutex<Option<AppHandle>>> = OnceLock::new();
static ACTIVE_CHAT: OnceLock<Mutex<Option<String>>> = OnceLock::new();
static PENDING_WATCHED: OnceLock<Mutex<HashMap<String, WatchedChat>>> = OnceLock::new();

fn app_handle_store() -> &'static Mutex<Option<AppHandle>> {
    APP_HANDLE.get_or_init(|| Mutex::new(None))
}

pub fn set_app_handle(app: AppHandle) {
    *app_handle_store().lock() = Some(app);
}

fn activate_window_and_chat(chat_id: Option<&str>) {
    let Some(app) = app_handle_store().lock().clone() else {
        return;
    };
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    if let Some(cid) = chat_id.filter(|s| !s.trim().is_empty()) {
        let _ = app.emit("open-chat", json!({ "id": cid }));
    }
}

fn active_chat_store() -> &'static Mutex<Option<String>> {
    ACTIVE_CHAT.get_or_init(|| Mutex::new(None))
}

fn pending_watched_store() -> &'static Mutex<HashMap<String, WatchedChat>> {
    PENDING_WATCHED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn normalize_chat_id(id: &str) -> &str {
    let trimmed = id.trim();
    trimmed.strip_prefix("orca:").unwrap_or(trimmed)
}

/// Records which chat or room is currently open on screen (`None` for the Home view).
pub fn set_active_chat(id: Option<String>) {
    let clean = id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    *active_chat_store().lock() = clean;
}

/// Returns `true` only when the main window is focused AND the user is viewing `target_id`.
fn should_suppress_for_chat(win_focused: bool, active_chat: Option<&str>, target_id: &str) -> bool {
    if !win_focused {
        return false;
    }
    let Some(active) = active_chat else {
        return false;
    };
    normalize_chat_id(active) == normalize_chat_id(target_id)
}

pub fn is_watching(app: &AppHandle, target_id: &str) -> bool {
    let win_focused = app
        .get_webview_window("main")
        .map(|w| {
            w.is_focused().unwrap_or(false)
                && w.is_visible().unwrap_or(false)
                && !w.is_minimized().unwrap_or(false)
        })
        .unwrap_or(false);
    let active = active_chat_store().lock().clone();
    should_suppress_for_chat(win_focused, active.as_deref(), target_id)
}

/// Marks a newly started single-chat turn (bound to its `message_id`) so fast turns that finish
/// before the next watcher poll are still noticed and never confused with an older turn.
/// If another message was already queued for `session_id` before the watcher drained it,
/// appends this message as a joined follow-up instead of overwriting the primary turn.
pub fn watch_started_chat(
    session_id: String,
    agent: String,
    title: String,
    message_id: Option<String>,
) {
    let sid = normalize_chat_id(&session_id).to_string();
    if sid.is_empty() {
        return;
    }
    let clean_mid = message_id.filter(|s| !s.trim().is_empty());
    let now = now_ms();
    let mut store = pending_watched_store().lock();
    if let Some(existing) = store.get_mut(&sid) {
        if let Some(mid) = clean_mid {
            existing.joined_messages.push((mid, now));
        }
        return;
    }
    store.insert(
        sid,
        WatchedChat {
            agent,
            title,
            message_id: clean_mid,
            joined_messages: Vec::new(),
            started_at: now,
            retries: 0,
        },
    );
}

/// Merges a newly sent message into the watcher's active map. If `sid` is already working,
/// attaches the follow-up message to `joined_messages` instead of replacing the running turn.
pub fn merge_watched_chat(
    at_work: &mut HashMap<String, WatchedChat>,
    sid: String,
    started: WatchedChat,
) {
    if let Some(existing) = at_work.get_mut(&sid) {
        if let Some(mid) = started.message_id {
            existing.joined_messages.push((mid, started.started_at));
        }
        existing.joined_messages.extend(started.joined_messages);
        existing.retries = 0;
    } else {
        at_work.insert(sid, started);
    }
}

pub fn take_watched_chats() -> HashMap<String, WatchedChat> {
    std::mem::take(&mut *pending_watched_store().lock())
}

pub fn already_notified(seen: &HashMap<String, String>, session_id: &str, sig: &str) -> bool {
    !sig.is_empty() && seen.get(session_id).map(|s| s.as_str()) == Some(sig)
}

/// Records a finished turn signature for `session_id` after notification delivery succeeds
/// (or when the user is already viewing the chat). Returns `false` if already recorded.
pub fn record_notified_turn(seen: &mut HashMap<String, String>, session_id: &str, sig: &str) -> bool {
    if sig.is_empty() {
        return true;
    }
    if seen.get(session_id).map(|s| s.as_str()) == Some(sig) {
        return false;
    }
    if seen.len() > 500 {
        seen.clear();
    }
    seen.insert(session_id.to_string(), sig.to_string());
    true
}

/// Returns `true` only when Windows has no saved `ShowInActionCenter` choice yet, so an explicit
/// user opt-out (`Some(0)`) is never overwritten on startup.
fn should_initialize_action_center(existing: Option<u32>) -> bool {
    existing.is_none()
}

// ---------------------------------------------------------------------------
// Windows AppUserModelID Registration & Readiness Checks
// ---------------------------------------------------------------------------

fn wide_null(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn reg_set_sz(subkey: &str, name: &str, value: &str) -> bool {
    let subkey_w = wide_null(subkey);
    let name_w = wide_null(name);
    let val_w = wide_null(value);
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        if RegCreateKeyW(HKEY_CURRENT_USER, subkey_w.as_ptr(), &mut hkey) != ERROR_SUCCESS {
            return false;
        }
        let ok = RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_SZ,
            val_w.as_ptr() as *const u8,
            (val_w.len() * 2) as u32,
        ) == ERROR_SUCCESS;
        RegCloseKey(hkey);
        ok
    }
}

fn reg_set_dword(subkey: &str, name: &str, value: u32) -> bool {
    let subkey_w = wide_null(subkey);
    let name_w = wide_null(name);
    let bytes = value.to_le_bytes();
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        if RegCreateKeyW(HKEY_CURRENT_USER, subkey_w.as_ptr(), &mut hkey) != ERROR_SUCCESS {
            return false;
        }
        let ok = RegSetValueExW(
            hkey,
            name_w.as_ptr(),
            0,
            REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        ) == ERROR_SUCCESS;
        RegCloseKey(hkey);
        ok
    }
}

fn reg_get_dword(subkey: &str, name: &str) -> Option<u32> {
    let subkey_w = wide_null(subkey);
    let name_w = wide_null(name);
    let mut hkey: HKEY = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return None;
        }
        let mut kind: u32 = 0;
        let mut data: u32 = 0;
        let mut len: u32 = std::mem::size_of::<u32>() as u32;
        let status = RegQueryValueExW(
            hkey,
            name_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            &mut data as *mut u32 as *mut u8,
            &mut len,
        );
        RegCloseKey(hkey);
        if status == ERROR_SUCCESS && kind == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }
}

fn ensure_icon_file() -> Option<String> {
    let path = paths::app_data_dir().join("icon.ico");
    if !path.is_file() {
        let _ = std::fs::write(&path, BUNDLED_ICON);
    }
    path.is_file().then(|| path.to_string_lossy().to_string())
}

/// Registers the AppUserModelID for the current user in Windows registry and sets the process ID.
pub fn register_windows_registry() {
    if cfg!(test) {
        return;
    }
    let app_id_w = wide_null(APP_ID);
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(app_id_w.as_ptr());
    }
    let aumid_key = format!(r"Software\Classes\AppUserModelId\{APP_ID}");
    let _ = reg_set_sz(&aumid_key, "DisplayName", DISPLAY_NAME);
    if let Some(icon) = ensure_icon_file() {
        let _ = reg_set_sz(&aumid_key, "IconUri", &icon);
    }
    let _ = reg_set_sz(&aumid_key, "IconBackgroundColor", "0");
    let _ = reg_set_dword(&aumid_key, "ShowInSettings", 1);

    // Initialize Action Center visibility only if Windows does not have a user preference yet,
    // never overwriting an explicit user choice (`ShowInActionCenter == 0` or `Enabled == 0`).
    let settings_key = format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{APP_ID}");
    if should_initialize_action_center(reg_get_dword(&settings_key, "ShowInActionCenter")) {
        let _ = reg_set_dword(&settings_key, "ShowInActionCenter", 1);
    }
}

/// Updates the Start Menu shortcut's `System.AppUserModel.ID` so Windows Notification Settings
/// displays Orca Control cleanly with its icon. Skips dev builds inside `target\debug|release`.
fn ensure_start_menu_shortcut() {
    if cfg!(test) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe_str = exe.to_string_lossy().to_string();
    let low = exe_str.to_ascii_lowercase();
    if low.contains(r"\target\debug\") || low.contains(r"\target\release\") {
        return;
    }
    let start_menu = paths::roaming_app_data()
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs");
    if !start_menu.is_dir() {
        return;
    }
    let existing = start_menu.join("orca-control.lnk");
    let lnk = if existing.is_file() {
        existing
    } else {
        start_menu.join("Orca Control.lnk")
    };
    let icon = ensure_icon_file().unwrap_or_else(|| exe_str.clone());
    let esc = |s: &str| s.replace('\'', "''");
    let ps = format!(
        r#"
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;

[StructLayout(LayoutKind.Sequential, Pack = 4)]
public struct PROPERTYKEY {{
    public Guid fmtid;
    public uint pid;
}}

[StructLayout(LayoutKind.Explicit)]
public struct PROPVARIANT {{
    [FieldOffset(0)] public ushort vt;
    [FieldOffset(8)] public IntPtr ptr;
}}

[ComImport, Guid("00021401-0000-0000-C000-000000000046")]
public class ShellLink {{}}

[ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("000214F9-0000-0000-C000-000000000046")]
public interface IShellLinkW {{
    void GetPath([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszFile, int cchMaxPath, IntPtr pfd, uint fFlags);
    void GetIDList(out IntPtr ppidl);
    void SetIDList(IntPtr pidl);
    void GetDescription([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszName, int cchMaxName);
    void SetDescription([MarshalAs(UnmanagedType.LPWStr)] string pszName);
    void GetWorkingDirectory([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszDir, int cchMaxPath);
    void SetWorkingDirectory([MarshalAs(UnmanagedType.LPWStr)] string pszDir);
    void GetArguments([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszArgs, int cchMaxPath);
    void SetArguments([MarshalAs(UnmanagedType.LPWStr)] string pszArgs);
    void GetHotkey(out ushort pwHotkey);
    void SetHotkey(ushort wHotkey);
    void GetShowCmd(out int piShowCmd);
    void SetShowCmd(int iShowCmd);
    void GetIconLocation([Out, MarshalAs(UnmanagedType.LPWStr)] StringBuilder pszIconPath, int cchIconPath, out int piIcon);
    void SetIconLocation([MarshalAs(UnmanagedType.LPWStr)] string pszIconPath, int iIcon);
    void SetRelativePath([MarshalAs(UnmanagedType.LPWStr)] string pszPathRel, uint dwReserved);
    void Resolve(IntPtr hwnd, uint fFlags);
    void SetPath([MarshalAs(UnmanagedType.LPWStr)] string pszFile);
}}

[ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
public interface IPropertyStore {{
    void GetCount(out uint cProps);
    void GetAt(uint iProp, out PROPERTYKEY pkey);
    void GetValue(ref PROPERTYKEY key, out PROPVARIANT pv);
    void SetValue(ref PROPERTYKEY key, ref PROPVARIANT pv);
    void Commit();
}}

[ComImport, InterfaceType(ComInterfaceType.InterfaceIsIUnknown), Guid("0000010b-0000-0000-C000-000000000046")]
public interface IPersistFile {{
    void GetClassID(out Guid pClassID);
    void IsDirty();
    void Load([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, uint dwMode);
    void Save([MarshalAs(UnmanagedType.LPWStr)] string pszFileName, [MarshalAs(UnmanagedType.Bool)] bool fRemember);
    void SaveCompleted([MarshalAs(UnmanagedType.LPWStr)] string pszFileName);
    void GetCurFile([MarshalAs(UnmanagedType.LPWStr)] out string ppszFileName);
}}

public static class ShortcutAumid {{
    [DllImport("ole32.dll")]
    private static extern int PropVariantClear(ref PROPVARIANT pvar);

    public static void Save(string lnkPath, string target, string workDir, string iconPath, string appId) {{
        var link = (IShellLinkW)new ShellLink();
        link.SetPath(target);
        link.SetWorkingDirectory(workDir);
        link.SetIconLocation(iconPath, 0);
        link.SetDescription("Orca Control");
        var store = (IPropertyStore)link;
        var key = new PROPERTYKEY {{ fmtid = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"), pid = 5 }};
        var pv = new PROPVARIANT {{ vt = 31, ptr = Marshal.StringToCoTaskMemUni(appId) }};
        try {{
            store.SetValue(ref key, ref pv);
            store.Commit();
        }} finally {{
            PropVariantClear(ref pv);
        }}
        ((IPersistFile)link).Save(lnkPath, true);
    }}
}}
"@
[ShortcutAumid]::Save('{lnk}', '{exe}', '{wd}', '{icon}', '{app_id}')
"#,
        lnk = esc(&lnk.to_string_lossy()),
        exe = esc(&exe_str),
        wd = esc(&exe.parent().unwrap_or_else(|| Path::new(".")).to_string_lossy()),
        icon = esc(&icon),
        app_id = esc(APP_ID),
    );
    let _ = Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// Runs once at app startup to register Windows notifications without blocking the window.
pub fn init_on_startup() {
    REGISTERED.get_or_init(|| {
        register_windows_registry();
        std::thread::spawn(ensure_start_menu_shortcut);
    });
}

/// Checks Windows notification settings and Focus Assist / Do Not Disturb.
pub fn check_windows_warning() -> Option<&'static str> {
    if cfg!(test) {
        return None;
    }
    if reg_get_dword(
        r"Software\Microsoft\Windows\CurrentVersion\PushNotifications",
        "ToastEnabled",
    ) == Some(0)
    {
        return Some("win_off");
    }
    let app_settings = format!(r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings\{APP_ID}");
    if reg_get_dword(&app_settings, "Enabled") == Some(0) {
        return Some("win_app_off");
    }
    let mut state = 0i32;
    let hr = unsafe { SHQueryUserNotificationState(&mut state) };
    if hr == 0 && state != QUNS_ACCEPTS_NOTIFICATIONS {
        return Some("win_dnd");
    }
    None
}

// ---------------------------------------------------------------------------
// Unified Notification Delivery
// ---------------------------------------------------------------------------

/// Sends a native Windows toast notification directly through WinRT using our registered APP_ID.
pub fn send(title: &str, body: &str) -> Result<(), String> {
    send_for_chat(title, body, None)
}

/// Sends a clickable native Windows toast notification that focuses Orca Control (and optionally opens `chat_id`).
pub fn send_for_chat(title: &str, body: &str, chat_id: Option<&str>) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    init_on_startup();
    let target = chat_id.map(str::to_string);
    let mut toast = Toast::new(APP_ID)
        .title(title)
        .sound(Some(Sound::Default))
        .duration(ToastDuration::Short)
        .on_activated(move |_| {
            activate_window_and_chat(target.as_deref());
            Ok(())
        });
    if !body.trim().is_empty() {
        toast = toast.text1(body);
    }
    toast.show().map_err(|e| format!("{e:?}"))
}

/// Sends an actionable Windows approval notification with inline Approve / Deny buttons when available.
pub fn send_approval(
    title: &str,
    body: &str,
    chat_id: &str,
    session_id: &str,
    item_id: &str,
    revision: i64,
    approve_opt: Option<(&str, &str)>,
    deny_opt: Option<(&str, &str)>,
) -> Result<(), String> {
    if cfg!(test) {
        return Ok(());
    }
    init_on_startup();
    let cid = chat_id.to_string();
    let sid = session_id.to_string();
    let iid = item_id.to_string();
    let approve_id = approve_opt.map(|(id, _)| id.to_string());
    let deny_id = deny_opt.map(|(id, _)| id.to_string());

    let mut toast = Toast::new(APP_ID)
        .title(title)
        .sound(Some(Sound::Default))
        .duration(ToastDuration::Long);
    if !body.trim().is_empty() {
        toast = toast.text1(body);
    }
    if let Some((_, label)) = approve_opt {
        toast = toast.add_button(label, "approve");
    }
    if let Some((_, label)) = deny_opt {
        toast = toast.add_button(label, "deny");
    }
    toast = toast.on_activated(move |action| {
        match action.as_deref() {
            Some("approve") => {
                if let Some(opt) = approve_id.clone() {
                    let (s, i) = (sid.clone(), iid.clone());
                    std::thread::spawn(move || {
                        let _ = crate::orca_rpc::respond_to_approval(&s, &i, revision, &opt);
                    });
                } else {
                    activate_window_and_chat(Some(&cid));
                }
            }
            Some("deny") => {
                if let Some(opt) = deny_id.clone() {
                    let (s, i) = (sid.clone(), iid.clone());
                    std::thread::spawn(move || {
                        let _ = crate::orca_rpc::respond_to_approval(&s, &i, revision, &opt);
                    });
                } else {
                    activate_window_and_chat(Some(&cid));
                }
            }
            _ => {
                activate_window_and_chat(Some(&cid));
            }
        }
        Ok(())
    });
    toast.show().map_err(|e| format!("{e:?}"))
}

/// Sends a localized notification only when notifications are enabled in app preferences.
/// Retries briefly in the background if a transient Windows delivery error occurs.
pub fn notify_if_enabled(ar_title: &str, en_title: &str, ar_body: &str, en_body: &str) {
    let p = prefs::get_prefs();
    if !p.notifications {
        return;
    }
    let (title, body) = if p.lang == "ar" {
        (ar_title.to_string(), ar_body.to_string())
    } else {
        (en_title.to_string(), en_body.to_string())
    };
    if send(&title, &body).is_err() && !cfg!(test) {
        std::thread::spawn(move || {
            for delay_ms in [1000u64, 3000u64] {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                if !prefs::get_prefs().notifications || send(&title, &body).is_ok() {
                    break;
                }
            }
        });
    }
}

/// Sends a test notification on demand and reports any Windows or app-level blocker.
pub fn send_test() -> Value {
    register_windows_registry();
    let p = prefs::get_prefs();
    let warning = if !p.notifications {
        Some("app_off")
    } else {
        check_windows_warning()
    };
    let (title, body) = if p.lang == "ar" {
        ("Orca Control", "الإشعارات شغّالة بنجاح! ده إشعار تجريبي.")
    } else {
        ("Orca Control", "Notifications are working! This is a test alert.")
    };
    match send(title, body) {
        Ok(()) => json!({ "ok": true, "warning": warning, "error": Value::Null }),
        Err(err) => json!({ "ok": false, "warning": warning, "error": err }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suppresses_only_when_viewing_the_exact_finished_chat() {
        // Another app is focused -> always notify
        assert!(!should_suppress_for_chat(false, Some("orca:abc"), "abc"));
        assert!(!should_suppress_for_chat(false, Some("room:r1"), "room:r1"));

        // App is focused on Home -> notify
        assert!(!should_suppress_for_chat(true, None, "abc"));

        // App is focused on a DIFFERENT chat or room -> notify
        assert!(!should_suppress_for_chat(true, Some("orca:other"), "abc"));
        assert!(!should_suppress_for_chat(true, Some("room:r2"), "room:r1"));

        // App is focused on THIS exact chat or room -> suppress
        assert!(should_suppress_for_chat(true, Some("orca:abc"), "abc"));
        assert!(should_suppress_for_chat(true, Some("abc"), "orca:abc"));
        assert!(should_suppress_for_chat(true, Some("room:r1"), "room:r1"));
    }

    #[test]
    fn fast_started_chat_is_recorded_and_drained_once() {
        watch_started_chat(
            "orca:fast1".into(),
            "codex".into(),
            "Quick check".into(),
            Some("msg-fast-1".into()),
        );
        watch_started_chat(
            "orca:fast1".into(),
            "codex".into(),
            "Follow-up".into(),
            Some("msg-fast-2".into()),
        );
        let batch = take_watched_chats();
        assert!(batch.contains_key("fast1"));
        assert_eq!(batch["fast1"].agent, "codex");
        assert_eq!(batch["fast1"].message_id.as_deref(), Some("msg-fast-1"));
        assert_eq!(batch["fast1"].joined_messages.len(), 1);
        assert_eq!(batch["fast1"].joined_messages[0].0, "msg-fast-2");
        assert!(take_watched_chats().is_empty());
    }

    #[test]
    fn duplicate_turn_signatures_never_notify_twice() {
        let mut seen = HashMap::new();
        assert!(!already_notified(&seen, "s1", "turn-1"));
        assert!(record_notified_turn(&mut seen, "s1", "turn-1"));
        assert!(already_notified(&seen, "s1", "turn-1"));
        assert!(!record_notified_turn(&mut seen, "s1", "turn-1"));
        assert!(record_notified_turn(&mut seen, "s1", "turn-2"));
        assert!(record_notified_turn(&mut seen, "s2", "turn-1"));
    }

    #[test]
    fn respects_existing_action_center_preference() {
        assert!(should_initialize_action_center(None));
        assert!(!should_initialize_action_center(Some(0)));
        assert!(!should_initialize_action_center(Some(1)));
    }
}
