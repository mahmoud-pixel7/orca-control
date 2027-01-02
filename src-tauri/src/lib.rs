mod auto_continue;
mod codex_direct;
mod guard;
mod hex_dictation;
mod limits;
#[cfg(test)]
mod live_tests;
mod mobile_bridge;
mod notifications;
mod orca_control;
mod orca_rpc;
mod paths;
mod prefs;
mod processes;
mod rooms;
mod sessions;
mod sqlite_win;
mod storage;
mod turns;
mod visuals;
mod workspaces;

use crate::auto_continue::AutoContinueInput;
use crate::orca_rpc::CREATE_NO_WINDOW;
use crate::prefs::UserPrefs;
use crate::rooms::ParticipantSpec;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WindowEvent};

// ---------------------------------------------------------------------------
// Tauri Async Commands (all blocking I/O offloaded to blocking pool)
// ---------------------------------------------------------------------------

#[tauri::command]
async fn get_app_state(force: Option<bool>) -> Result<Value, String> {
    let f = force.unwrap_or(false);
    tokio::task::spawn_blocking(move || sessions::build_app_state(f))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_sessions(force: Option<bool>) -> Result<Value, String> {
    let f = force.unwrap_or(false);
    tokio::task::spawn_blocking(move || sessions::get_all_sessions(f))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_session_detail(id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if id.starts_with("room:") {
            rooms::get_room_detail(&id)
        } else if id.starts_with("orca:") {
            let sid = sessions::parse_orca_session_id(&id)?;
            sessions::build_orca_detail(&sid)
        } else {
            sessions::build_archive_detail(&id)
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_agent_models(agent: String, force: Option<bool>) -> Result<Value, String> {
    let f = force.unwrap_or(false);
    tokio::task::spawn_blocking(move || sessions::get_agent_models(&agent, f))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn launch_session(
    agent: String,
    workspace: Option<String>,
    prompt: String,
    model: Option<String>,
    effort: Option<String>,
    attachments: Option<Vec<String>>,
    client_message_id: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if let Some(hit) = sessions::check_idempotent_send(client_message_id.as_deref()) {
            return Ok(hit);
        }
        let att = attachments.unwrap_or_default();
        let full_prompt = sessions::format_prompt_with_attachments(&prompt, &att, false);
        let op_id = orca_rpc::resolve_operation_id(client_message_id.as_deref());
        let res = sessions::launch_orca_session(
            &agent,
            workspace.as_deref(),
            &full_prompt,
            model.as_deref(),
            effort.as_deref(),
            &op_id,
        )?;
        sessions::record_idempotent_send(client_message_id.as_deref(), &res);
        if let Some(sid) = res.get("sessionId").and_then(|v| v.as_str()) {
            let title = orca_rpc::truncate_clean(full_prompt.trim(), 70);
            let msg_id = res
                .get("messageId")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            notifications::watch_started_chat(sid.to_string(), agent.clone(), title, msg_id);
        }
        Ok(res)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn send_message(
    id: String,
    text: String,
    agent: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    attachments: Option<Vec<String>>,
    client_message_id: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if let Some(hit) = sessions::check_idempotent_send(client_message_id.as_deref()) {
            return Ok(hit);
        }
        let att = attachments.unwrap_or_default();
        if codex_direct::is_codex_chat_id(&id) {
            auto_continue::notify_user_took_over(&id);
            let res = codex_direct::send_direct_message_with_attachments(
                &id,
                &text,
                model.as_deref(),
                effort.as_deref(),
                &att,
            )?;
            sessions::record_idempotent_send(client_message_id.as_deref(), &res);
            return Ok(res);
        }
        if let Ok(sid) = sessions::parse_orca_session_id(&id) {
            auto_continue::notify_user_took_over(&sid);
        }
        let full_text = sessions::format_prompt_with_attachments(&text, &att, false);
        let op_id = orca_rpc::resolve_operation_id(client_message_id.as_deref());
        let res = sessions::send_orca_message(
            &id,
            &full_text,
            agent.as_deref(),
            model.as_deref(),
            effort.as_deref(),
            &op_id,
        )?;
        sessions::record_idempotent_send(client_message_id.as_deref(), &res);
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
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn create_room(
    participants: Vec<ParticipantSpec>,
    workspace: Option<String>,
    prompt: String,
    mode: Option<String>,
    auto_execute: Option<bool>,
    attachments: Option<Vec<String>>,
    client_message_id: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if let Some(hit) = sessions::check_idempotent_send(client_message_id.as_deref()) {
            return Ok(hit);
        }
        let att = attachments.unwrap_or_default();
        let full_prompt = sessions::format_prompt_with_attachments(&prompt, &att, false);
        let res = rooms::create_room(participants, workspace, full_prompt, mode, auto_execute)?;
        sessions::record_idempotent_send(client_message_id.as_deref(), &res);
        Ok(res)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn send_room_message(
    room_id: String,
    text: String,
    target_agents: Option<Vec<String>>,
    attachments: Option<Vec<String>>,
    client_message_id: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if let Some(hit) = sessions::check_idempotent_send(client_message_id.as_deref()) {
            return Ok(hit);
        }
        let att = attachments.unwrap_or_default();
        let full_text = sessions::format_prompt_with_attachments(&text, &att, false);
        let res = rooms::send_room_message(&room_id, full_text, target_agents)?;
        sessions::record_idempotent_send(client_message_id.as_deref(), &res);
        Ok(res)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn update_room_participant(
    room_id: String,
    action: String,
    agent: String,
    model: Option<String>,
    effort: Option<String>,
    active: Option<bool>,
    role: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        rooms::update_room_participants(&room_id, &action, &agent, model, effort, active, role)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_room_mode(
    room_id: String,
    mode: Option<String>,
    auto_execute: Option<bool>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || rooms::set_room_mode(&room_id, mode.as_deref(), auto_execute))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_room_chain(
    room_id: String,
    enabled: bool,
    deputies: Vec<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || rooms::set_room_chain(&room_id, enabled, deputies))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn room_discuss_round(room_id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || rooms::trigger_discuss_round(&room_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn room_execute_lead(room_id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || rooms::trigger_execute_lead(&room_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn room_review(room_id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || rooms::trigger_review(&room_id))
        .await
        .map_err(|e| e.to_string())?
}

/// Has the improvements the person picked carried out.
#[tauri::command]
async fn room_do_ideas(room_id: String, message_id: String, picks: Vec<usize>) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || rooms::do_ideas(&room_id, &message_id, &picks))
        .await
        .map_err(|e| e.to_string())?
}

/// Removes one message still waiting behind a single chat's running turn.
#[tauri::command]
async fn cancel_queued_message(id: String, msg_id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let sid = sessions::parse_orca_session_id(&id)?;
        orca_rpc::delete_queued_message(&sid, &msg_id)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Delivers a waiting message at once, cutting off what the agent is doing.
#[tauri::command]
async fn send_queued_now(id: String, msg_id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let sid = sessions::parse_orca_session_id(&id)?;
        orca_rpc::send_queued_now(&sid, &msg_id)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn promote_to_room(
    orca_id: String,
    agent: String,
    model: Option<String>,
    effort: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        rooms::promote_session_to_room(
            &orca_id,
            ParticipantSpec {
                agent,
                model,
                effort,
                role: Some("advisor".to_string()),
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn cancel_chat(id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if id.starts_with("room:") {
            rooms::cancel_room(&id)
        } else if codex_direct::is_codex_chat_id(&id) {
            auto_continue::notify_user_took_over(&id);
            codex_direct::cancel_direct_chat(&id)
        } else {
            let sid = sessions::parse_orca_session_id(&id)?;
            auto_continue::notify_user_took_over(&sid);
            let result = orca_rpc::stop_session(&sid)?;
            Ok(json!({ "ok": result.stopped, "dropped": result.dropped }))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_session_pinned(id: String, pinned: bool) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let pinned_sessions = prefs::set_session_pinned(&id, pinned)?;
        Ok(json!({ "ok": true, "pinned": pinned, "pinnedSessions": pinned_sessions }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn rename_chat(id: String, title: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        if id.starts_with("room:") {
            rooms::rename_room(&id, &title)
        } else {
            let sid = sessions::parse_orca_session_id(&id)?;
            orca_rpc::rename_session(&sid, &title)?;
            Ok(json!({ "ok": true }))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn delete_room(room_id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || rooms::delete_room(&room_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn reveal_in_orca(id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let sid = if id.starts_with("orca:") {
            sessions::parse_orca_session_id(&id)?
        } else {
            id
        };
        orca_rpc::reveal_session(&sid)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn respond_approval(
    session_id: String,
    item_id: String,
    revision: i64,
    option_id: String,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        orca_rpc::respond_to_approval(&session_id, &item_id, revision, &option_id)?;
        Ok(json!({ "ok": true }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn respond_question(
    session_id: String,
    item_id: String,
    revision: i64,
    option_id: Option<String>,
    answers: Option<Value>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        sessions::answer_question_or_fallback(
            &session_id,
            &item_id,
            revision,
            option_id.as_deref(),
            answers,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn start_orca(mode: Option<String>) -> Result<Value, String> {
    let m = mode.unwrap_or_else(|| prefs::get_prefs().orca_preferred_mode);
    tokio::task::spawn_blocking(move || orca_control::start_orca(&m))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn stop_orca() -> Result<Value, String> {
    tokio::task::spawn_blocking(orca_control::stop_orca)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn repair_and_optimize_orca(
    repair_paths: bool,
    apply_low_ram: bool,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        orca_control::patch_orca_settings(repair_paths, apply_low_ram)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn save_prefs(app: AppHandle, next: UserPrefs) -> Result<UserPrefs, String> {
    let saved = tokio::task::spawn_blocking(move || prefs::save_prefs(next))
        .await
        .map_err(|e| e.to_string())??;
    if let Some(win) = app.get_webview_window("main") {
        let theme = if saved.theme == "light" {
            tauri::Theme::Light
        } else {
            tauri::Theme::Dark
        };
        let _ = win.set_theme(Some(theme));
    }
    Ok(saved)
}

#[tauri::command]
async fn save_auto_continue(input: AutoContinueInput) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        let saved = auto_continue::save_rule(input)?;
        serde_json::to_value(saved).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn clear_auto_continue(id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || auto_continue::clear_rule(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn hex_status() -> Result<Value, String> {
    tokio::task::spawn_blocking(hex_dictation::get_status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn hex_start(app: AppHandle) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || hex_dictation::start_dictation(app))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn hex_stop() -> Result<Value, String> {
    tokio::task::spawn_blocking(hex_dictation::finish_dictation)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn hex_cancel() -> Result<Value, String> {
    tokio::task::spawn_blocking(hex_dictation::cancel_dictation)
        .await
        .map_err(|e| e.to_string())?
}

/// Opens a web link from a reply in the default browser.
#[tauri::command]
async fn open_link(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.chars().any(char::is_whitespace) {
        return Err("Not a web link".to_string());
    }
    Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", &url])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_home_path() -> String {
    paths::home_dir().to_string_lossy().to_string()
}

/// Opens Windows' modern native File Explorer folder picker (`IFileOpenDialog` + `FOS_PICKFOLDERS`).
#[tauri::command]
async fn pick_folder(window: tauri::WebviewWindow, initial: Option<String>) -> Result<Option<String>, String> {
    let owner_hwnd: isize = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    tokio::task::spawn_blocking(move || workspaces::pick_folder_native(owner_hwnd, initial))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_workspaces(force: Option<bool>) -> Result<Value, String> {
    let f = force.unwrap_or(false);
    tokio::task::spawn_blocking(move || workspaces::list_workspaces(f))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn hide_workspace(path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        prefs::hide_workspace(&path)?;
        Ok(workspaces::list_workspaces(true))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn unhide_workspace(path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        prefs::unhide_workspace(&path)?;
        Ok(workspaces::list_workspaces(true))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn clear_hidden_workspaces() -> Result<Value, String> {
    tokio::task::spawn_blocking(|| {
        prefs::clear_hidden_workspaces()?;
        Ok(workspaces::list_workspaces(true))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn set_workspace_sources(mode: String, agents: Vec<String>) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        prefs::set_workspace_sources(&mode, agents)?;
        Ok(workspaces::list_workspaces(true))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn set_active_chat(id: Option<String>) {
    notifications::set_active_chat(id);
}

#[tauri::command]
async fn test_notification() -> Result<Value, String> {
    tokio::task::spawn_blocking(notifications::send_test)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn mobile_status() -> Result<Value, String> {
    tokio::task::spawn_blocking(mobile_bridge::get_status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn mobile_set_enabled(enabled: bool) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || mobile_bridge::set_enabled(enabled))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn mobile_create_offer() -> Result<Value, String> {
    tokio::task::spawn_blocking(mobile_bridge::create_offer)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn mobile_revoke_device(device_id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || mobile_bridge::revoke_device(&device_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn mobile_open_tailscale() -> Result<Value, String> {
    tokio::task::spawn_blocking(mobile_bridge::open_tailscale_gui)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn read_visual(
    kind: Option<String>,
    session_id: Option<String>,
    file: Option<String>,
    src: Option<String>,
    theme: Option<String>,
    id: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        visuals::read_visual_json(
            kind.as_deref().unwrap_or("orca"),
            session_id.as_deref(),
            file.as_deref(),
            src.as_deref(),
            theme.as_deref().unwrap_or("dark"),
            id.as_deref().unwrap_or("v"),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn read_chat_image(
    session_id: Option<String>,
    src: String,
    workspace_path: Option<String>,
) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || {
        visuals::read_chat_image_json(session_id.as_deref(), &src, workspace_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn upload_attachment(name: String, data_base64: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || sessions::save_attachment_base64(&name, &data_base64))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn pick_attachments(initial: Option<String>) -> Result<Vec<Value>, String> {
    tokio::task::spawn_blocking(move || {
        let init_dir = initial
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(paths::expand_workspace_path)
            .filter(|p| p.is_dir())
            .unwrap_or_else(paths::home_dir);
        let init_esc = init_dir.to_string_lossy().replace('\'', "''");
        let ps = format!(
            r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Title = 'Attach images or files'
$dlg.InitialDirectory = '{init_esc}'
$dlg.Filter = 'All supported files|*.*|Images|*.png;*.jpg;*.jpeg;*.webp;*.gif;*.bmp'
$dlg.Multiselect = $true
$owner = New-Object System.Windows.Forms.Form
$owner.TopMost = $true
$res = $dlg.ShowDialog($owner)
$owner.Dispose()
if ($res -eq [System.Windows.Forms.DialogResult]::OK) {{
    foreach ($f in $dlg.FileNames) {{
        Write-Output $f
    }}
}}
"#
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-STA", "-Command", &ps])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        let text = String::from_utf8_lossy(&output.stdout);
        let mut saved = Vec::new();
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(item) = sessions::save_attachment_from_path(trimmed) {
                saved.push(item);
            }
        }
        Ok(saved)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_session_files(id: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || sessions::get_session_files(&id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn read_session_file(id: String, path: String) -> Result<Value, String> {
    tokio::task::spawn_blocking(move || sessions::read_session_file(&id, &path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn open_path_in_explorer(path: String) -> Result<(), String> {
    let clean = path.trim();
    if clean.is_empty() {
        return Err("INVALID_PATH".to_string());
    }
    let p = std::path::Path::new(clean);
    if p.is_file() {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", p.to_string_lossy()))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    } else if p.is_dir() {
        Command::new("explorer.exe")
            .arg(p.to_string_lossy().to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    } else {
        Err("PATH_NOT_FOUND".to_string())
    }
}

#[tauri::command]
async fn open_chat_file(
    session_id: Option<String>,
    src: String,
    workspace_path: Option<String>,
    reveal: Option<bool>,
) -> Result<(), String> {
    let path = tokio::task::spawn_blocking(move || {
        visuals::resolve_chat_local_file(session_id.as_deref(), &src, workspace_path.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    let should_reveal = reveal.unwrap_or(false) || visuals::is_dangerous_executable(&path);
    if should_reveal {
        Command::new("explorer.exe")
            .arg(format!("/select,{}", path.to_string_lossy()))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    } else {
        Command::new("explorer.exe")
            .arg(path.to_string_lossy().to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[tauri::command]
async fn open_visual_in_browser(
    kind: Option<String>,
    session_id: Option<String>,
    file: Option<String>,
    src: Option<String>,
) -> Result<(), String> {
    let path = tokio::task::spawn_blocking(move || {
        visuals::resolve_visual_file_for_browser(
            kind.as_deref().unwrap_or("orca"),
            session_id.as_deref(),
            file.as_deref(),
            src.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    let url = format!(
        "file:///{}",
        path.to_string_lossy().replace('\\', "/").trim_start_matches('/')
    );
    Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", &url])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn parse_query_params(query: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let dk = percent_encoding::percent_decode_str(&k.replace('+', " "))
            .decode_utf8_lossy()
            .into_owned();
        let dv = percent_encoding::percent_decode_str(&v.replace('+', " "))
            .decode_utf8_lossy()
            .into_owned();
        map.insert(dk, dv);
    }
    map
}

fn handle_visual_protocol_request(
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    let uri_path = request.uri().path();
    let query = request.uri().query().unwrap_or("");
    let params = parse_query_params(query);

    if uri_path == "/media" {
        let src = params.get("src").map(String::as_str).unwrap_or("");
        let session_id = params.get("sessionId").map(String::as_str);
        let workspace_path = params.get("workspacePath").map(String::as_str);
        let range_hdr = request
            .headers()
            .get("range")
            .and_then(|v| v.to_str().ok());
        let resolved = visuals::resolve_chat_local_file(session_id, src, workspace_path);
        return match resolved.and_then(|p| visuals::read_media_slice(&p, range_hdr)) {
            Ok(slice) => {
                let status = if slice.is_partial {
                    tauri::http::StatusCode::PARTIAL_CONTENT
                } else {
                    tauri::http::StatusCode::OK
                };
                let mut builder = tauri::http::Response::builder()
                    .status(status)
                    .header("Content-Type", slice.mime)
                    .header("Accept-Ranges", "bytes")
                    .header("Content-Length", slice.bytes.len().to_string())
                    .header("Cache-Control", "no-store")
                    .header("Access-Control-Allow-Origin", "*");
                if slice.is_partial {
                    builder = builder.header(
                        "Content-Range",
                        format!("bytes {}-{}/{}", slice.start, slice.end, slice.total_len),
                    );
                }
                builder
                    .body(slice.bytes)
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
            }
            Err(err) => {
                let code = if err == "INVALID_RANGE" {
                    tauri::http::StatusCode::RANGE_NOT_SATISFIABLE
                } else {
                    tauri::http::StatusCode::NOT_FOUND
                };
                tauri::http::Response::builder()
                    .status(code)
                    .header("Content-Type", "text/plain; charset=utf-8")
                    .header("Access-Control-Allow-Origin", "*")
                    .body(err.into_bytes())
                    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
            }
        };
    }

    let kind = params.get("kind").map(String::as_str).unwrap_or("orca");
    let session_id = params.get("sessionId").map(String::as_str);
    let file = params.get("file").map(String::as_str);
    let src = params.get("src").map(String::as_str);
    let theme = params.get("theme").map(String::as_str).unwrap_or("dark");
    let vid = params.get("id").map(String::as_str).unwrap_or("v");

    match visuals::load_prepared_visual(kind, session_id, file, src, theme, vid, false) {
        Ok((html, _)) => tauri::http::Response::builder()
            .status(tauri::http::StatusCode::OK)
            .header("Content-Type", "text/html; charset=utf-8")
            .header("Content-Security-Policy", visuals::VISUAL_CSP)
            .header("Cache-Control", "no-store")
            .body(html.into_bytes())
            .unwrap_or_else(|_| tauri::http::Response::new(Vec::new())),
        Err(err) => {
            let body = format!(
                "<!DOCTYPE html><html><body style=\"margin:0;padding:16px;font:14px system-ui,sans-serif;color:#b0b8c0;background:#14171c;\">{}</body></html>",
                err
            );
            tauri::http::Response::builder()
                .status(tauri::http::StatusCode::NOT_FOUND)
                .header("Content-Type", "text/html; charset=utf-8")
                .header("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'")
                .body(body.into_bytes())
                .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
        }
    }
}

// ---------------------------------------------------------------------------
// Background Watcher: Approvals and Finished Chats (Native Windows Notifications)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum ChatOutcome {
    StillWorking,
    Notify { title: String, sig: String },
    DoneSilent,
}

const UNSEEN_MESSAGE_TIMEOUT_MS: i64 = 120_000;
const LOST_JOINED_MESSAGE_MS: i64 = 45_000;

/// Returns `true` when `message_id` was accepted into an already-running turn that finished
/// after `message_id` was submitted (answered mid-turn without opening a separate turn).
fn answered_inside_latest_turn(page: &Value, message_id: &str) -> bool {
    if page.get("working").and_then(|v| v.as_bool()).unwrap_or(false) {
        return false;
    }
    if turns::still_to_answer(page, message_id, false) {
        return false;
    }
    let submitted_at = page
        .get("submissions")
        .and_then(|v| v.as_array())
        .and_then(|a| {
            a.iter().rev().find(|s| {
                s.get("clientMessageId").and_then(|v| v.as_str()) == Some(message_id)
                    || s.get("queuedMessageId").and_then(|v| v.as_str()) == Some(message_id)
            })
        })
        .filter(|s| s.get("dispatchState").and_then(|v| v.as_str()) == Some("accepted"))
        .and_then(|s| s.get("submittedAt"))
        .and_then(|v| v.as_i64());
    let completed_at = turns::latest_turn(page)
        .and_then(|t| t.get("completedAt").or_else(|| t.get("endedAt")))
        .and_then(|v| v.as_i64());
    matches!((submitted_at, completed_at), (Some(sub), Some(done)) if done >= sub)
}

/// Inspects a history page to determine whether a watched single-chat turn (including any
/// follow-up messages sent mid-turn) has completely finished.
fn inspect_chat_ending(
    page: &Value,
    chat: &notifications::WatchedChat,
    armed: bool,
    arabic: bool,
    now: i64,
) -> ChatOutcome {
    let mut final_report = match chat.message_id.as_deref() {
        Some(mid) => {
            let r = turns::report_for_message(page, mid);
            if r.phase == turns::TurnPhase::Pending && answered_inside_latest_turn(page, mid) {
                turns::latest_report(page)
            } else if matches!(
                r.phase,
                turns::TurnPhase::Pending | turns::TurnPhase::Queued | turns::TurnPhase::Running
            ) {
                return ChatOutcome::StillWorking;
            } else if r.phase == turns::TurnPhase::Unknown {
                return if now.saturating_sub(chat.started_at) > UNSEEN_MESSAGE_TIMEOUT_MS {
                    ChatOutcome::DoneSilent
                } else {
                    ChatOutcome::StillWorking
                };
            } else {
                r
            }
        }
        None => {
            if page["working"] == json!(true) {
                return ChatOutcome::StillWorking;
            }
            let r = turns::latest_report(page);
            if !r.phase.is_settled() {
                return ChatOutcome::StillWorking;
            }
            r
        }
    };

    // Check every follow-up message sent while this chat was working:
    // - If any follow-up is still running/queued, keep waiting.
    // - If any follow-up failed or was rejected (e.g., usage limit reached), never report success.
    // - Otherwise, if answered mid-turn inside the primary turn, `still_to_answer` becomes false once done.
    let mut failed_followup: Option<(turns::TurnReport, String)> = None;
    for (jid, jat) in &chat.joined_messages {
        let jr = turns::report_for_message(page, jid);
        let opened_own_turn = jr.turn_item_id.is_some() && jr.turn_item_id != final_report.turn_item_id;
        if opened_own_turn {
            if !jr.phase.is_settled() {
                return ChatOutcome::StillWorking;
            }
            if jr.phase == turns::TurnPhase::Failed {
                let keep_prev = failed_followup
                    .as_ref()
                    .map_or(false, |(prev, _)| prev.limit.is_some() && jr.limit.is_none());
                if !keep_prev {
                    failed_followup = Some((jr, jid.clone()));
                }
            } else {
                final_report = jr;
            }
        } else if jr.phase == turns::TurnPhase::Failed {
            let keep_prev = failed_followup
                .as_ref()
                .map_or(false, |(prev, _)| prev.limit.is_some() && jr.limit.is_none());
            if !keep_prev {
                failed_followup = Some((jr, jid.clone()));
            }
        } else if jr.phase != turns::TurnPhase::Cancelled
            && turns::still_to_answer(page, jid, now.saturating_sub(*jat) < LOST_JOINED_MESSAGE_MS)
        {
            return ChatOutcome::StillWorking;
        }
    }

    let failed_jid = if let Some((fail_report, fail_jid)) = failed_followup {
        final_report = fail_report;
        Some(fail_jid)
    } else {
        None
    };

    let rejected_without_turn = failed_jid.is_some() && final_report.turn_item_id.is_none();
    // Auto-continue only steps in when `latest_report` itself failed on a usage limit.
    // Non-limit failures and rejected follow-ups are not handled by auto-continue, so we must notify.
    let latest = turns::latest_report(page);
    let handled_by_auto = armed
        && latest.phase == turns::TurnPhase::Failed
        && latest.limit.is_some();

    let name = limits::agent_display_name(&chat.agent);
    let sig = final_report.turn_item_id.unwrap_or_else(|| {
        failed_jid
            .map(|m| format!("rejected:{m}"))
            .or_else(|| chat.joined_messages.last().map(|(m, _)| format!("msg:{m}")))
            .or_else(|| chat.message_id.as_ref().map(|m| format!("msg:{m}")))
            .unwrap_or_else(|| {
                page.pointer("/liveCursor/sequence")
                    .map(|v| v.to_string())
                    .unwrap_or_default()
            })
    });
    let title = match final_report.phase {
        turns::TurnPhase::Done if arabic => Some(format!("{name} خلّص")),
        turns::TurnPhase::Done => Some(format!("{name} is done")),
        turns::TurnPhase::Failed if handled_by_auto => None,
        turns::TurnPhase::Failed => Some(match (final_report.limit.is_some(), rejected_without_turn, arabic) {
            (true, _, true) => format!("حد {name} خلص قبل ما يكمّل"),
            (true, _, false) => format!("{name} hit its limit before finishing"),
            (false, true, true) => format!("في رسالة ما اتنفّذتش مع {name}"),
            (false, true, false) => format!("A follow-up message failed in {name}"),
            (false, false, true) => format!("{name} وقف قبل ما يخلّص"),
            (false, false, false) => format!("{name} stopped before finishing"),
        }),
        _ => None,
    };
    match title {
        Some(title) => ChatOutcome::Notify { title, sig },
        None => ChatOutcome::DoneSilent,
    }
}

/// Attempts to deliver a finished-turn notification, recording `sig` ONLY after delivery succeeds
/// (or when the user is already watching the chat). Returns `true` if the watcher should keep
/// `chat` queued for a bounded retry on the next tick.
fn deliver_chat_notification<F>(
    sid: &str,
    chat: &mut notifications::WatchedChat,
    title: &str,
    sig: &str,
    watching: bool,
    notified_turns: &mut HashMap<String, String>,
    send_fn: F,
) -> bool
where
    F: FnOnce(&str, &str) -> Result<(), String>,
{
    if watching {
        notifications::record_notified_turn(notified_turns, sid, sig);
        return false;
    }
    if notifications::already_notified(notified_turns, sid, sig) {
        return false;
    }
    match send_fn(title, &chat.title) {
        Ok(()) => {
            notifications::record_notified_turn(notified_turns, sid, sig);
            false
        }
        Err(_) => {
            if chat.retries < notifications::MAX_SEND_RETRIES {
                chat.retries += 1;
                true
            } else {
                false
            }
        }
    }
}

fn spawn_chat_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        let mut notified: HashSet<String> = HashSet::new();
        let mut prompt_retries: HashMap<String, u8> = HashMap::new();
        let mut notified_turns: HashMap<String, String> = HashMap::new();
        let mut at_work: HashMap<String, notifications::WatchedChat> = HashMap::new();
        loop {
            std::thread::sleep(Duration::from_secs(3));
            let p = prefs::get_prefs();
            if !p.notifications {
                at_work.clear();
                prompt_retries.clear();
                let _ = notifications::take_watched_chats();
                continue;
            }
            if !paths::orca_runtime_json().is_file() {
                continue;
            }
            // Attach follow-up messages sent while a chat is already working, or start watching new ones.
            for (sid, started) in notifications::take_watched_chats() {
                notifications::merge_watched_chat(&mut at_work, sid, started);
            }
            let Some(scan) = sessions::scan_live_chats() else {
                continue;
            };
            let prompts = scan.prompts;
            let active_keys: HashSet<String> = prompts
                .iter()
                .filter_map(|pr| {
                    let sid = pr.get("sessionId").and_then(|v| v.as_str())?;
                    let iid = pr.get("itemId").and_then(|v| v.as_str())?;
                    Some(format!("{sid}:{iid}"))
                })
                .collect();
            notified.retain(|k| active_keys.contains(k));
            prompt_retries.retain(|k, _| active_keys.contains(k));

            // Rooms speak for their own members
            let in_rooms = rooms::all_room_orca_session_ids();
            let now = orca_rpc::now_ms();
            let prev_work = std::mem::take(&mut at_work);
            for (sid, live) in scan.at_work {
                if let Some(mut existing) = prev_work.get(&sid).cloned() {
                    if !live.title.trim().is_empty() {
                        existing.title = live.title;
                    }
                    if !live.agent.trim().is_empty() {
                        existing.agent = live.agent;
                    }
                    at_work.insert(sid, existing);
                } else {
                    at_work.insert(
                        sid,
                        notifications::WatchedChat {
                            agent: live.agent,
                            title: live.title,
                            message_id: None,
                            joined_messages: Vec::new(),
                            started_at: now,
                            retries: 0,
                        },
                    );
                }
            }

            for (sid, mut chat) in prev_work {
                if at_work.contains_key(&sid) || in_rooms.contains(&sid) {
                    continue;
                }
                let Ok(page) = orca_rpc::history_page(&sid, 20, 5_000) else {
                    if chat.retries < notifications::MAX_SEND_RETRIES {
                        chat.retries += 1;
                        at_work.insert(sid, chat);
                    }
                    continue;
                };
                match inspect_chat_ending(
                    &page,
                    &chat,
                    auto_continue::is_armed(&sid),
                    p.lang == "ar",
                    now,
                ) {
                    ChatOutcome::StillWorking => {
                        at_work.insert(sid, chat);
                    }
                    ChatOutcome::DoneSilent => {}
                    ChatOutcome::Notify { title, sig } => {
                        let watching = notifications::is_watching(&app, &sid);
                        let chat_target = format!("orca:{sid}");
                        let retry = deliver_chat_notification(
                            &sid,
                            &mut chat,
                            &title,
                            &sig,
                            watching,
                            &mut notified_turns,
                            |t, b| notifications::send_for_chat(t, b, Some(&chat_target)),
                        );
                        if retry {
                            at_work.insert(sid, chat);
                        }
                    }
                }
            }

            for pr in &prompts {
                let Some(sid) = pr.get("sessionId").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Some(iid) = pr.get("itemId").and_then(|v| v.as_str()) else {
                    continue;
                };
                let key = format!("{sid}:{iid}");
                if notified.contains(&key) {
                    continue;
                }
                if notifications::is_watching(&app, sid) {
                    notified.insert(key);
                    continue;
                }
                let agent = pr
                    .get("agentName")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Agent");
                let title_txt = pr
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Action needed");
                let (n_title, n_body) = if p.lang == "ar" {
                    (format!("{agent} مستني ردك"), title_txt.to_string())
                } else {
                    (format!("{agent} is waiting for you"), title_txt.to_string())
                };
                let chat_id = pr
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or(sid);
                let kind = pr.get("kind").and_then(|v| v.as_str()).unwrap_or("");
                let revision = pr.get("revision").and_then(|v| v.as_i64()).unwrap_or(0);
                let opts = pr.get("options").and_then(|v| v.as_array());
                let approve_opt = (kind == "approval").then(|| {
                    opts.and_then(|a| {
                        a.iter()
                            .find(|o| {
                                let intent = o.get("intent").and_then(|v| v.as_str()).unwrap_or("");
                                intent != "deny" && intent != "reject" && intent != "cancel"
                            })
                            .or_else(|| a.first())
                            .and_then(|o| {
                                Some((
                                    o.get("id")?.as_str()?,
                                    o.get("label").and_then(|v| v.as_str()).unwrap_or(if p.lang == "ar" { "موافقة" } else { "Approve" }),
                                ))
                            })
                    })
                }).flatten();
                let deny_opt = (kind == "approval").then(|| {
                    opts.and_then(|a| {
                        a.iter()
                            .find(|o| {
                                let intent = o.get("intent").and_then(|v| v.as_str()).unwrap_or("");
                                intent == "deny" || intent == "reject" || intent == "cancel"
                            })
                            .or_else(|| if a.len() >= 2 { a.last() } else { None })
                            .and_then(|o| {
                                Some((
                                    o.get("id")?.as_str()?,
                                    o.get("label").and_then(|v| v.as_str()).unwrap_or(if p.lang == "ar" { "رفض" } else { "Deny" }),
                                ))
                            })
                    })
                }).flatten();
                let delivered = if kind == "approval" && (approve_opt.is_some() || deny_opt.is_some()) {
                    notifications::send_approval(
                        &n_title,
                        &n_body,
                        chat_id,
                        sid,
                        iid,
                        revision,
                        approve_opt,
                        deny_opt,
                    )
                } else {
                    notifications::send_for_chat(&n_title, &n_body, Some(chat_id))
                };
                if delivered.is_ok() {
                    notified.insert(key);
                } else {
                    let count = prompt_retries.entry(key.clone()).or_insert(0);
                    *count += 1;
                    if *count >= notifications::MAX_SEND_RETRIES {
                        notified.insert(key);
                    }
                }
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Closing: Orca goes with the app
// ---------------------------------------------------------------------------

static CLOSING: AtomicBool = AtomicBool::new(false);
/// The app was opened again while it was still closing.
static REOPEN: AtomicBool = AtomicBool::new(false);

/// `(chats and rooms working now, those waiting for a limit to come back)`.
fn unfinished_work() -> (usize, usize) {
    // Nothing can be going on in an Orca that is still coming up or does not answer
    let direct_working = codex_direct::working_count();
    let up = !orca_control::is_starting() && orca_rpc::runtime_rpc("status.get", json!({}), 1_500).is_ok();
    if !up {
        return (direct_working, auto_continue::waiting_count());
    }
    let sessions = sessions::get_all_sessions(false);
    let rows = sessions["items"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let count = |states: &[&str]| {
        rows.iter()
            .filter(|r| r["live"] == json!(true) && r["state"].as_str().map_or(false, |s| states.contains(&s)))
            .count()
    };
    let rooms_waiting = rows
        .iter()
        .filter(|r| r["source"] == json!("room") && r["state"] == json!("waiting_reset"))
        .count();
    (count(&["working", "waiting"]).max(direct_working), rooms_waiting + auto_continue::waiting_count())
}

/// What the owner's App Center starts this program with to ask the open one to close for an update.
const CLOSE_ARGUMENT: &str = "--close";

/// Closes the app, after asking on the page when that would cut something off.
fn request_close(app: AppHandle) {
    std::thread::spawn(move || {
        let (working, waiting) = unfinished_work();
        if working + waiting == 0 {
            quit(app);
        } else {
            show_main_window(&app);
            let _ = app.emit("confirm-close", json!({ "working": working, "waiting": waiting }));
        }
    });
}

fn quit(app: AppHandle) {
    if CLOSING.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
    std::thread::spawn(move || {
        mobile_bridge::stop_server();
        let _ = hex_dictation::cancel_dictation();
        orca_control::stop_with_app();
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if REOPEN.load(Ordering::SeqCst) {
                // Gives up its place as the only copy first, or the new one would hand over to it
                tauri_plugin_single_instance::destroy(&handle);
                let _ = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).spawn());
            }
            handle.exit(0);
        });
    });
}

/// The answer to `confirm-close`: close everything, or carry on in the tray.
#[tauri::command]
fn close_app(app: AppHandle, keep_running: bool) {
    if !keep_running {
        quit(app);
    } else if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn run() {
    tauri::Builder::default()
        .register_uri_scheme_protocol("orcavisual", |_ctx, request| {
            handle_visual_protocol_request(request)
        })
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|arg| arg == CLOSE_ARGUMENT) {
                request_close(app.clone());
            } else if CLOSING.load(Ordering::SeqCst) {
                REOPEN.store(true, Ordering::SeqCst);
            } else {
                show_main_window(app);
            }
        }))
        .setup(|app| {
            if std::env::args().any(|arg| arg == CLOSE_ARGUMENT) {
                std::process::exit(0); // nothing is open to close
            }
            let show_i = MenuItem::with_id(app, "show", "Open Orca Control", true, None::<&str>)?;
            let headless_i =
                MenuItem::with_id(app, "start_headless", "Start Orca (Low RAM)", true, None::<&str>)?;
            let desktop_i =
                MenuItem::with_id(app, "start_desktop", "Open Orca Desktop", true, None::<&str>)?;
            let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_i, &headless_i, &desktop_i, &quit_i])?;

            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("Orca Control")
                .show_menu_on_left_click(false)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => show_main_window(app),
                    "start_headless" => {
                        std::thread::spawn(|| {
                            let _ = orca_control::start_orca("headless");
                        });
                    }
                    "start_desktop" => {
                        std::thread::spawn(|| {
                            let _ = orca_control::start_orca("desktop");
                        });
                    }
                    "quit" => quit(app.clone()),
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        show_main_window(tray.app_handle());
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }
            let _ = tray_builder.build(app)?;

            if let Some(win) = app.get_webview_window("main") {
                let p = prefs::get_prefs();
                let theme = if p.theme == "light" {
                    tauri::Theme::Light
                } else {
                    tauri::Theme::Dark
                };
                let _ = win.set_theme(Some(theme));
            }
            notifications::init_on_startup();
            notifications::set_app_handle(app.handle().clone());
            codex_direct::set_app_handle(app.handle().clone());
            mobile_bridge::start_with_app(app.handle().clone());
            orca_control::start_with_app(app.handle().clone());
            spawn_chat_watcher(app.handle().clone());
            auto_continue::spawn_watcher(app.handle().clone());
            orca_control::spawn_agent_update_watcher(app.handle().clone());
            rooms::spawn_team_watcher(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if prefs::get_prefs().keep_in_tray {
                    let _ = window.hide();
                } else {
                    request_close(window.app_handle().clone());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_app_state,
            get_sessions,
            get_session_detail,
            get_agent_models,
            launch_session,
            send_message,
            create_room,
            send_room_message,
            update_room_participant,
            set_room_mode,
            set_room_chain,
            room_discuss_round,
            room_execute_lead,
            room_review,
            room_do_ideas,
            cancel_queued_message,
            send_queued_now,
            promote_to_room,
            cancel_chat,
            set_session_pinned,
            rename_chat,
            delete_room,
            reveal_in_orca,
            respond_approval,
            respond_question,
            start_orca,
            stop_orca,
            repair_and_optimize_orca,
            save_prefs,
            save_auto_continue,
            clear_auto_continue,
            hex_status,
            hex_start,
            hex_stop,
            hex_cancel,
            get_home_path,
            open_link,
            close_app,
            pick_folder,
            get_workspaces,
            hide_workspace,
            unhide_workspace,
            clear_hidden_workspaces,
            set_workspace_sources,
            set_active_chat,
            test_notification,
            mobile_status,
            mobile_set_enabled,
            mobile_create_offer,
            mobile_revoke_device,
            mobile_open_tailscale,
            read_visual,
            read_chat_image,
            open_visual_in_browser,
            upload_attachment,
            pick_attachments,
            get_session_files,
            read_session_file,
            open_path_in_explorer,
            open_chat_file,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Orca Control");
}

#[cfg(test)]
mod watcher_tests {
    use super::*;

    fn watched(mid: Option<&str>, started_at: i64) -> notifications::WatchedChat {
        notifications::WatchedChat {
            agent: "codex".into(),
            title: "Test task".into(),
            message_id: mid.map(str::to_string),
            joined_messages: Vec::new(),
            started_at,
            retries: 0,
        }
    }

    #[test]
    fn message_bound_watch_ignores_previous_completed_turn_and_catches_fast_new_turn() {
        let now = 1_800_000_000_000_i64;
        let chat = watched(Some("msg-2"), now - 2_000);

        // Before Turn 2 appears on the page, Turn 1 is still the latestTurn (completed).
        // Must stay StillWorking instead of falsely notifying for Turn 1!
        let old_page = json!({
            "working": false,
            "submissions": [{ "clientMessageId": "msg-2", "dispatchState": "accepted" }],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "completed", "userItemId": "orca:msg-1" }
            },
            "items": []
        });
        assert_eq!(
            inspect_chat_ending(&old_page, &chat, false, false, now),
            ChatOutcome::StillWorking
        );

        // Fast Turn 2 completes before scan_live_chats ever saw it working:
        let done_page = json!({
            "working": false,
            "submissions": [{ "clientMessageId": "msg-2", "dispatchState": "accepted" }],
            "latestTurn": {
                "itemId": "turn-2",
                "turn": { "state": "completed", "userItemId": "orca:msg-2" }
            },
            "items": []
        });
        assert_eq!(
            inspect_chat_ending(&done_page, &chat, false, false, now),
            ChatOutcome::Notify {
                title: "Codex is done".into(),
                sig: "turn-2".into(),
            }
        );
    }

    #[test]
    fn failed_notification_does_not_mark_notified_and_retries_until_success() {
        let mut chat = watched(Some("msg-2"), 1000);
        let mut seen = HashMap::new();

        // First attempt fails -> NOT marked notified, queued for retry (retries = 1)
        let retry1 = deliver_chat_notification(
            "s1",
            &mut chat,
            "Codex is done",
            "turn-2",
            false,
            &mut seen,
            |_, _| Err("transient".into()),
        );
        assert!(retry1);
        assert_eq!(chat.retries, 1);
        assert!(!notifications::already_notified(&seen, "s1", "turn-2"));

        // Second attempt succeeds -> marked notified, no more retry
        let retry2 = deliver_chat_notification(
            "s1",
            &mut chat,
            "Codex is done",
            "turn-2",
            false,
            &mut seen,
            |_, _| Ok(()),
        );
        assert!(!retry2);
        assert!(notifications::already_notified(&seen, "s1", "turn-2"));

        // Duplicate call for same turn is skipped without calling send
        let mut called = false;
        let retry3 = deliver_chat_notification(
            "s1",
            &mut chat,
            "Codex is done",
            "turn-2",
            false,
            &mut seen,
            |_, _| {
                called = true;
                Ok(())
            },
        );
        assert!(!retry3);
        assert!(!called);
    }

    #[test]
    fn mid_turn_followup_answered_in_same_turn_notifies_once_on_completion() {
        let now = 1_800_000_000_000_i64;
        let mut active = HashMap::new();
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-1"), now - 10_000));
        // User sends a follow-up message while Turn 1 is still working
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-2"), now - 5_000));
        let mut chat = active.remove("s1").unwrap();
        assert_eq!(chat.message_id.as_deref(), Some("msg-1"));
        assert_eq!(chat.joined_messages.len(), 1);
        assert_eq!(chat.joined_messages[0].0, "msg-2");

        // While Turn 1 is still running -> StillWorking
        let running = json!({
            "working": true,
            "submissions": [
                { "clientMessageId": "msg-1", "dispatchState": "accepted", "submittedAt": now - 10_000 },
                { "clientMessageId": "msg-2", "dispatchState": "accepted", "submittedAt": now - 5_000 }
            ],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "running", "userItemId": "orca:msg-1", "startedAt": now - 10_000 }
            },
            "items": []
        });
        assert_eq!(inspect_chat_ending(&running, &chat, false, false, now), ChatOutcome::StillWorking);

        // Turn 1 finishes having answered BOTH msg-1 and msg-2 inside Turn 1 -> notifies ONCE!
        let completed = json!({
            "working": false,
            "submissions": [
                { "clientMessageId": "msg-1", "dispatchState": "accepted", "submittedAt": now - 10_000 },
                { "clientMessageId": "msg-2", "dispatchState": "accepted", "submittedAt": now - 5_000 }
            ],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "completed", "userItemId": "orca:msg-1", "startedAt": now - 10_000, "completedAt": now - 1_000 }
            },
            "items": []
        });
        assert_eq!(
            inspect_chat_ending(&completed, &chat, false, false, now),
            ChatOutcome::Notify {
                title: "Codex is done".into(),
                sig: "turn-1".into(),
            }
        );

        // Even if the watcher hadn't seen Turn 1 before msg-2 was sent, completedAt >= submittedAt still notifies!
        let mid_only = watched(Some("msg-2"), now - 5_000);
        assert_eq!(
            inspect_chat_ending(&completed, &mid_only, false, false, now),
            ChatOutcome::Notify {
                title: "Codex is done".into(),
                sig: "turn-1".into(),
            }
        );

        // Delivery deduplication guarantees exactly ONE notification for turn-1
        let mut seen = HashMap::new();
        let mut count = 0;
        let _ = deliver_chat_notification("s1", &mut chat, "Codex is done", "turn-1", false, &mut seen, |_, _| {
            count += 1;
            Ok(())
        });
        let _ = deliver_chat_notification("s1", &mut chat, "Codex is done", "turn-1", false, &mut seen, |_, _| {
            count += 1;
            Ok(())
        });
        assert_eq!(count, 1);
    }

    #[test]
    fn mid_turn_followup_queued_for_separate_turn_waits_for_second_turn() {
        let now = 1_800_000_000_000_i64;
        let mut active = HashMap::new();
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-1"), now - 10_000));
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-2"), now - 5_000));
        let chat = active.remove("s1").unwrap();

        // Turn 1 finished, but msg-2 is still queued -> must keep waiting (StillWorking)
        let queued_page = json!({
            "working": false,
            "queuedMessages": [{ "messageId": "msg-2", "state": "waiting" }],
            "submissions": [{ "clientMessageId": "msg-1", "dispatchState": "accepted" }],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "completed", "userItemId": "orca:msg-1" }
            },
            "items": []
        });
        assert_eq!(inspect_chat_ending(&queued_page, &chat, false, false, now), ChatOutcome::StillWorking);

        // Turn 2 opens and completes for msg-2 -> notifies once for turn-2
        let done_turn2 = json!({
            "working": false,
            "queuedMessages": [],
            "submissions": [
                { "clientMessageId": "msg-1", "dispatchState": "accepted" },
                { "clientMessageId": "msg-2", "dispatchState": "accepted" }
            ],
            "latestTurn": {
                "itemId": "turn-2",
                "turn": { "state": "completed", "userItemId": "orca:msg-2" }
            },
            "items": [
                { "itemId": "turn-1", "body": { "kind": "turn", "state": "completed", "userItemId": "orca:msg-1" } }
            ]
        });
        assert_eq!(
            inspect_chat_ending(&done_turn2, &chat, false, false, now),
            ChatOutcome::Notify {
                title: "Codex is done".into(),
                sig: "turn-2".into(),
            }
        );
    }

    #[test]
    fn rejected_followup_after_successful_turn_reports_failure_not_success() {
        let now = 1_800_000_000_000_i64;
        let mut active = HashMap::new();
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-1"), now - 15_000));
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-2"), now - 8_000));
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-3"), now - 4_000));
        let chat = active.remove("s1").unwrap();

        // Turn 1 succeeded, msg-2 was accepted mid-turn, but msg-3 was rejected due to usage limit
        let limit_rejected = json!({
            "working": false,
            "submissions": [
                { "clientMessageId": "msg-1", "dispatchState": "accepted" },
                { "clientMessageId": "msg-2", "dispatchState": "accepted" },
                {
                    "clientMessageId": "msg-3",
                    "dispatchState": "rejected",
                    "rejection": { "kind": "usageLimitReached" }
                }
            ],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "completed", "userItemId": "orca:msg-1" }
            },
            "items": []
        });
        assert_eq!(
            inspect_chat_ending(&limit_rejected, &chat, false, false, now),
            ChatOutcome::Notify {
                title: "Codex hit its limit before finishing".into(),
                sig: "rejected:msg-3".into(),
            }
        );
        assert_eq!(
            inspect_chat_ending(&limit_rejected, &chat, false, true, now),
            ChatOutcome::Notify {
                title: "حد Codex خلص قبل ما يكمّل".into(),
                sig: "rejected:msg-3".into(),
            }
        );

        // If msg-2 failed while msg-3 is still queued/running, wait until msg-3 settles, then still report failure
        let mixed_still_queued = json!({
            "working": false,
            "queuedMessages": [{ "messageId": "msg-3", "state": "waiting" }],
            "submissions": [
                { "clientMessageId": "msg-1", "dispatchState": "accepted" },
                { "clientMessageId": "msg-2", "dispatchState": "rejected", "reason": "agent crashed" }
            ],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "completed", "userItemId": "orca:msg-1" }
            },
            "items": []
        });
        assert_eq!(
            inspect_chat_ending(&mixed_still_queued, &chat, false, false, now),
            ChatOutcome::StillWorking
        );

        // Once msg-3 is accepted (or completes), the earlier failure on msg-2 is still reported
        let mixed_done = json!({
            "working": false,
            "queuedMessages": [],
            "submissions": [
                { "clientMessageId": "msg-1", "dispatchState": "accepted" },
                { "clientMessageId": "msg-2", "dispatchState": "rejected", "reason": "agent crashed" },
                { "clientMessageId": "msg-3", "dispatchState": "accepted" }
            ],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "completed", "userItemId": "orca:msg-1" }
            },
            "items": []
        });
        assert_eq!(
            inspect_chat_ending(&mixed_done, &chat, false, false, now),
            ChatOutcome::Notify {
                title: "A follow-up message failed in Codex".into(),
                sig: "rejected:msg-2".into(),
            }
        );
        assert_eq!(
            inspect_chat_ending(&mixed_done, &chat, false, true, now),
            ChatOutcome::Notify {
                title: "في رسالة ما اتنفّذتش مع Codex".into(),
                sig: "rejected:msg-2".into(),
            }
        );
    }

    #[test]
    fn rejected_followup_still_notifies_when_auto_continue_is_armed() {
        let now = 1_800_000_000_000_i64;
        let mut active = HashMap::new();
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-1"), now - 10_000));
        notifications::merge_watched_chat(&mut active, "s1".into(), watched(Some("msg-2"), now - 4_000));
        let chat = active.remove("s1").unwrap();

        // Turn 1 succeeded, follow-up msg-2 was rejected on usage limit while auto-continue is armed.
        // Auto-continue only inspects latestTurn (which is Done), so notifications MUST still alert!
        let limit_rejected = json!({
            "working": false,
            "submissions": [
                { "clientMessageId": "msg-1", "dispatchState": "accepted" },
                {
                    "clientMessageId": "msg-2",
                    "dispatchState": "rejected",
                    "rejection": { "kind": "usageLimitReached" }
                }
            ],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "completed", "userItemId": "orca:msg-1" }
            },
            "items": []
        });
        assert_eq!(
            inspect_chat_ending(&limit_rejected, &chat, true, false, now),
            ChatOutcome::Notify {
                title: "Codex hit its limit before finishing".into(),
                sig: "rejected:msg-2".into(),
            }
        );
        assert_eq!(
            inspect_chat_ending(&limit_rejected, &chat, true, true, now),
            ChatOutcome::Notify {
                title: "حد Codex خلص قبل ما يكمّل".into(),
                sig: "rejected:msg-2".into(),
            }
        );

        // Contrast 1: when latestTurn itself failed on a usage limit and auto-continue IS armed,
        // stay silent so auto-continue handles it and sends its own notification.
        let primary_limit_failed = json!({
            "working": false,
            "submissions": [{ "clientMessageId": "msg-1", "dispatchState": "accepted" }],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "failed", "outcome": "failure", "userItemId": "orca:msg-1" }
            },
            "items": [{
                "turnScope": { "turnItemId": "turn-1" },
                "body": { "kind": "error", "failure": { "kind": "usageLimitReached" }, "text": "Limit reached" }
            }]
        });
        let primary = watched(Some("msg-1"), now - 10_000);
        assert_eq!(
            inspect_chat_ending(&primary_limit_failed, &primary, true, false, now),
            ChatOutcome::DoneSilent
        );

        // Contrast 2: when latestTurn failed due to a normal (non-limit) error while auto-continue
        // is armed, auto-continue will NOT intervene, so notifications MUST still alert!
        let primary_normal_failed = json!({
            "working": false,
            "submissions": [{ "clientMessageId": "msg-1", "dispatchState": "accepted" }],
            "latestTurn": {
                "itemId": "turn-1",
                "turn": { "state": "failed", "outcome": "failure", "userItemId": "orca:msg-1" }
            },
            "items": [{
                "turnScope": { "turnItemId": "turn-1" },
                "body": { "kind": "error", "text": "unexpected crash" }
            }]
        });
        assert_eq!(
            inspect_chat_ending(&primary_normal_failed, &primary, true, false, now),
            ChatOutcome::Notify {
                title: "Codex stopped before finishing".into(),
                sig: "turn-1".into(),
            }
        );
        assert_eq!(
            inspect_chat_ending(&primary_normal_failed, &primary, true, true, now),
            ChatOutcome::Notify {
                title: "Codex وقف قبل ما يخلّص".into(),
                sig: "turn-1".into(),
            }
        );
    }
}
