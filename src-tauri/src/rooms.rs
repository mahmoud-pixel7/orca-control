//! Persistent Multi-Agent Rooms.
//! Lets the user pick 2+ agents (each with its own Model & Reasoning Effort) in ONE unified
//! conversation, sharing context across agents and running real Orca sessions under the hood.

use crate::limits::{agent_display_name, agent_monogram};
use crate::orca_rpc::{self, now_ms, truncate_clean};
use crate::paths;
use crate::sessions;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomParticipant {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub orca_session_id: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default)]
    pub working: bool,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub synced_assistant_count: usize,
    #[serde(default)]
    pub last_seen_room_msg_idx: usize,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMessage {
    pub id: String,
    pub role: String, // "user" | "assistant" | "note"
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Room {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub workspace_path: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub participants: Vec<RoomParticipant>,
    pub messages: Vec<RoomMessage>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantSpec {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

static ROOMS_LOCK: OnceLock<Mutex<Vec<Room>>> = OnceLock::new();

fn rooms_file() -> PathBuf {
    paths::app_data_dir().join("rooms.json")
}

fn store() -> &'static Mutex<Vec<Room>> {
    ROOMS_LOCK.get_or_init(|| {
        let loaded = std::fs::read_to_string(rooms_file())
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<Room>>(&s).ok())
            .unwrap_or_default();
        Mutex::new(loaded)
    })
}

fn persist(rooms: &[Room]) {
    if let Ok(body) = serde_json::to_string_pretty(rooms) {
        let _ = std::fs::write(rooms_file(), body);
    }
}

pub fn list_rooms_summary() -> Vec<Value> {
    let rooms = store().lock().clone();
    let mut out: Vec<Value> = rooms
        .into_iter()
        .map(|r| {
            let working = r.participants.iter().any(|p| p.working);
            let primary_agent = r
                .participants
                .first()
                .map(|p| p.agent.clone())
                .unwrap_or_else(|| "codex".into());
            let agents_used: Vec<String> = r.participants.iter().map(|p| p.agent.clone()).collect();
            json!({
                "id": r.id,
                "source": "room",
                "agent": primary_agent,
                "agentName": agent_display_name(&primary_agent),
                "monogram": agent_monogram(&primary_agent),
                "agentsUsed": agents_used,
                "participantCount": r.participants.len(),
                "live": true,
                "readOnly": false,
                "isRoom": true,
                "title": r.title,
                "updatedAt": r.updated_at,
                "workspace": r.workspace,
                "workspacePath": r.workspace_path,
                "state": if working { "working" } else { "done" },
            })
        })
        .collect();
    out.sort_by(|a, b| {
        let ua = a.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
        let ub = b.get("updatedAt").and_then(|v| v.as_i64()).unwrap_or(0);
        ub.cmp(&ua)
    });
    out
}

pub fn create_room(
    participants: Vec<ParticipantSpec>,
    workspace: Option<String>,
    prompt: String,
) -> Result<Value, String> {
    let prompt_clean = prompt.trim().to_string();
    if prompt_clean.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    if participants.is_empty() {
        return Err("NO_AGENTS_SELECTED".to_string());
    }

    let ws_path = match workspace.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(w) => paths::expand_workspace_path(w),
        None => paths::home_dir(),
    };
    let ws_full = ws_path.to_string_lossy().to_string();
    let ws_label = paths::path_label(&ws_full);
    crate::prefs::remember_workspace(&ws_full);

    let now = now_ms();
    let room_id = format!("room:{}", Uuid::new_v4());
    let mut room_parts = Vec::new();
    for spec in participants {
        if room_parts
            .iter()
            .any(|p: &RoomParticipant| p.agent == spec.agent)
        {
            continue;
        }
        room_parts.push(RoomParticipant {
            agent: spec.agent,
            model: spec.model.filter(|s| !s.trim().is_empty()),
            effort: spec.effort.filter(|s| !s.trim().is_empty()),
            orca_session_id: None,
            active: true,
            working: true,
            last_error: None,
            synced_assistant_count: 0,
            last_seen_room_msg_idx: 1,
        });
    }

    let room = Room {
        id: room_id.clone(),
        title: truncate_clean(&prompt_clean, 90),
        workspace: ws_label,
        workspace_path: ws_full.clone(),
        created_at: now,
        updated_at: now,
        participants: room_parts.clone(),
        messages: vec![RoomMessage {
            id: Uuid::new_v4().to_string(),
            role: "user".into(),
            agent: None,
            model: None,
            effort: None,
            text: prompt_clean.clone(),
            at: now,
        }],
    };

    {
        let mut guard = store().lock();
        guard.insert(0, room);
        persist(&guard);
    }

    // Dispatch launches in parallel across all chosen participants
    dispatch_room_turn(&room_id, &prompt_clean, None);

    Ok(json!({ "ok": true, "id": room_id }))
}

pub fn send_room_message(
    room_id: &str,
    text: String,
    target_agents: Option<Vec<String>>,
) -> Result<Value, String> {
    let text_clean = text.trim().to_string();
    if text_clean.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    let now = now_ms();

    // Parse optional @agent mentions if caller did not pass explicit target_agents
    let effective_targets = {
        let mut guard = store().lock();
        let room = guard
            .iter_mut()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "Room not found".to_string())?;

        let explicit = target_agents.filter(|v| !v.is_empty()).or_else(|| {
            let low = text_clean.to_ascii_lowercase();
            let mut mentioned = Vec::new();
            for p in &room.participants {
                let tag1 = format!("@{}", p.agent.to_ascii_lowercase());
                let tag2 = format!("@{}", agent_display_name(&p.agent).to_ascii_lowercase());
                if low.contains(&tag1) || low.contains(&tag2) {
                    mentioned.push(p.agent.clone());
                }
            }
            if mentioned.is_empty() {
                None
            } else {
                Some(mentioned)
            }
        });

        room.messages.push(RoomMessage {
            id: Uuid::new_v4().to_string(),
            role: "user".into(),
            agent: None,
            model: None,
            effort: None,
            text: text_clean.clone(),
            at: now,
        });
        room.updated_at = now;
        for p in &mut room.participants {
            let targeted = match &explicit {
                Some(list) => list.iter().any(|a| a == &p.agent),
                None => p.active,
            };
            if targeted {
                p.working = true;
                p.last_error = None;
            }
        }
        persist(&guard);
        explicit
    };

    dispatch_room_turn(room_id, &text_clean, effective_targets);
    Ok(json!({ "ok": true, "id": room_id }))
}

fn dispatch_room_turn(room_id: &str, user_text: &str, target_agents: Option<Vec<String>>) {
    let snapshot = {
        let guard = store().lock();
        guard.iter().find(|r| r.id == room_id).cloned()
    };
    let Some(room) = snapshot else {
        return;
    };

    let msg_len = room.messages.len();
    for p in room.participants {
        let targeted = match &target_agents {
            Some(list) => list.iter().any(|a| a == &p.agent),
            None => p.active,
        };
        if !targeted {
            continue;
        }

        // Build shared context from OTHER agents' replies that happened since this agent last spoke
        let mut peer_notes = Vec::new();
        for m in room.messages.iter().skip(p.last_seen_room_msg_idx) {
            if m.role == "assistant" {
                if let Some(a) = &m.agent {
                    if a != &p.agent {
                        peer_notes.push(format!(
                            "[{}]: {}",
                            agent_display_name(a),
                            truncate_clean(&m.text, 700)
                        ));
                    }
                }
            }
        }
        let full_prompt = if peer_notes.is_empty() {
            user_text.to_string()
        } else {
            format!(
                "[Shared room context from other agents]\n{}\n\n[User message]\n{}",
                peer_notes.join("\n\n"),
                user_text
            )
        };

        let rid = room_id.to_string();
        let ws = room.workspace_path.clone();
        let agent = p.agent.clone();
        let model = p.model.clone();
        let effort = p.effort.clone();
        let existing_sid = p.orca_session_id.clone();

        std::thread::spawn(move || {
            let outcome = match existing_sid {
                None => sessions::launch_orca_session(
                    &agent,
                    Some(&ws),
                    &full_prompt,
                    model.as_deref(),
                    effort.as_deref(),
                )
                .map(|v| {
                    v.get("sessionId")
                        .and_then(|s| s.as_str())
                        .map(|s| s.to_string())
                }),
                Some(sid) => sessions::send_orca_message(
                    &format!("orca:{sid}"),
                    &full_prompt,
                    Some(&agent),
                    model.as_deref(),
                    effort.as_deref(),
                )
                .map(|_| Some(sid)),
            };

            let mut guard = store().lock();
            if let Some(r) = guard.iter_mut().find(|r| r.id == rid) {
                if let Some(part) = r.participants.iter_mut().find(|x| x.agent == agent) {
                    part.last_seen_room_msg_idx = msg_len;
                    match outcome {
                        Ok(Some(sid)) => {
                            part.orca_session_id = Some(sid);
                            part.last_error = None;
                        }
                        Ok(None) => {
                            part.working = false;
                            part.last_error = Some("No session ID returned".into());
                        }
                        Err(e) => {
                            part.working = false;
                            part.last_error = Some(e.clone());
                            r.messages.push(RoomMessage {
                                id: Uuid::new_v4().to_string(),
                                role: "note".into(),
                                agent: Some(agent.clone()),
                                model: part.model.clone(),
                                effort: part.effort.clone(),
                                text: format!("{}: {e}", agent_display_name(&agent)),
                                at: now_ms(),
                            });
                        }
                    }
                }
                persist(&guard);
            }
        });
    }
}

/// Polls each participant's live Orca session, pulls any new assistant replies into the unified room timeline,
/// and surfaces pending approvals from any participant.
pub fn get_room_detail(room_id: &str) -> Result<Value, String> {
    let snapshot = {
        let guard = store().lock();
        guard
            .iter()
            .find(|r| r.id == room_id)
            .cloned()
            .ok_or_else(|| "Room not found".to_string())?
    };

    let mut handles = Vec::new();
    for p in &snapshot.participants {
        if let Some(sid) = &p.orca_session_id {
            let sid_c = sid.clone();
            let agent_c = p.agent.clone();
            handles.push(std::thread::spawn(move || {
                let hist = orca_rpc::runtime_rpc(
                    "agentSession.history",
                    json!({ "sessionId": sid_c, "direction": "tail", "limit": 80 }),
                    5000,
                );
                (agent_c, sid_c, hist)
            }));
        }
    }

    let mut pending_prompts = Vec::new();
    let mut results = Vec::new();
    for h in handles {
        if let Ok(item) = h.join() {
            results.push(item);
        }
    }

    let updated_room = {
        let mut guard = store().lock();
        let room = guard
            .iter_mut()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "Room not found".to_string())?;
        let mut changed = false;

        for (agent, sid, hist_res) in results {
            let Ok(hist) = hist_res else {
                continue;
            };
            let page = hist.get("page").unwrap_or(&Value::Null);
            let working = page
                .get("working")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let (items, prompts) = sessions::parse_orca_history(page);
            for mut pr in prompts {
                if let Some(obj) = pr.as_object_mut() {
                    obj.insert("sessionId".into(), json!(sid));
                    obj.insert("agent".into(), json!(agent));
                    obj.insert("agentName".into(), json!(agent_display_name(&agent)));
                }
                pending_prompts.push(pr);
            }

            let assistant_msgs: Vec<&Value> = items
                .iter()
                .filter(|it| {
                    it.get("type").and_then(|v| v.as_str()) == Some("message")
                        && it.get("role").and_then(|v| v.as_str()) == Some("assistant")
                })
                .collect();

            if let Some(part) = room.participants.iter_mut().find(|x| x.agent == agent) {
                if part.working != working {
                    // Only clear working once either Orca reports idle AND we got a reply or waited >15s
                    if working || assistant_msgs.len() > part.synced_assistant_count || (now_ms() - room.updated_at > 12_000) {
                        part.working = working;
                        changed = true;
                    }
                }
                if assistant_msgs.len() > part.synced_assistant_count {
                    for m in assistant_msgs.iter().skip(part.synced_assistant_count) {
                        let txt = m.get("text").and_then(|v| v.as_str()).unwrap_or("");
                        let at = m.get("at").and_then(|v| v.as_i64()).unwrap_or_else(now_ms);
                        room.messages.push(RoomMessage {
                            id: Uuid::new_v4().to_string(),
                            role: "assistant".into(),
                            agent: Some(agent.clone()),
                            model: part.model.clone(),
                            effort: part.effort.clone(),
                            text: txt.to_string(),
                            at,
                        });
                        room.updated_at = room.updated_at.max(at);
                    }
                    part.synced_assistant_count = assistant_msgs.len();
                    part.working = working;
                    changed = true;
                }
            }
        }

        let result_room = room.clone();
        if changed {
            persist(&guard);
        }
        result_room
    };

    let working_any = updated_room.participants.iter().any(|p| p.working);
    let items: Vec<Value> = updated_room
        .messages
        .iter()
        .map(|m| {
            if m.role == "note" {
                json!({
                    "type": "note",
                    "tone": "error",
                    "text": m.text,
                    "at": m.at,
                })
            } else {
                json!({
                    "type": "message",
                    "role": m.role,
                    "agent": m.agent,
                    "agentName": m.agent.as_deref().map(agent_display_name),
                    "monogram": m.agent.as_deref().map(agent_monogram),
                    "model": m.model,
                    "effort": m.effort,
                    "text": m.text,
                    "at": m.at,
                })
            }
        })
        .collect();

    let participants_out: Vec<Value> = updated_room
        .participants
        .iter()
        .map(|p| {
            json!({
                "agent": p.agent,
                "name": agent_display_name(&p.agent),
                "monogram": agent_monogram(&p.agent),
                "model": p.model,
                "effort": p.effort,
                "orcaSessionId": p.orca_session_id,
                "active": p.active,
                "working": p.working,
                "lastError": p.last_error,
            })
        })
        .collect();

    Ok(json!({
        "id": updated_room.id,
        "source": "room",
        "isRoom": true,
        "live": true,
        "readOnly": false,
        "title": updated_room.title,
        "updatedAt": updated_room.updated_at,
        "workspace": updated_room.workspace,
        "workspacePath": updated_room.workspace_path,
        "working": working_any,
        "state": if !pending_prompts.is_empty() { "waiting" } else if working_any { "working" } else { "done" },
        "participants": participants_out,
        "items": items,
        "pendingPrompts": pending_prompts,
    }))
}

pub fn update_room_participants(
    room_id: &str,
    action: &str,
    agent: &str,
    model: Option<String>,
    effort: Option<String>,
    active: Option<bool>,
) -> Result<Value, String> {
    let mut guard = store().lock();
    let room = guard
        .iter_mut()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "Room not found".to_string())?;
    let msg_count = room.messages.len();

    match action {
        "add" => {
            if !room.participants.iter().any(|p| p.agent == agent) {
                room.participants.push(RoomParticipant {
                    agent: agent.to_string(),
                    model: model.filter(|s| !s.trim().is_empty()),
                    effort: effort.filter(|s| !s.trim().is_empty()),
                    orca_session_id: None,
                    active: true,
                    working: false,
                    last_error: None,
                    synced_assistant_count: 0,
                    last_seen_room_msg_idx: 0,
                });
            }
        }
        "remove" => {
            if room.participants.len() <= 1 {
                return Err("Room must keep at least one agent".to_string());
            }
            room.participants.retain(|p| p.agent != agent);
        }
        "update" => {
            if let Some(p) = room.participants.iter_mut().find(|x| x.agent == agent) {
                if let Some(a) = active {
                    p.active = a;
                }
                if model.is_some() {
                    p.model = model.filter(|s| !s.trim().is_empty());
                }
                if effort.is_some() {
                    p.effort = effort.filter(|s| !s.trim().is_empty());
                }
                let _ = msg_count;
            }
        }
        _ => return Err("Unknown participant action".to_string()),
    }
    persist(&guard);
    Ok(json!({ "ok": true }))
}

pub fn cancel_room(room_id: &str) -> Result<Value, String> {
    let sids: Vec<String> = {
        let mut guard = store().lock();
        let Some(room) = guard.iter_mut().find(|r| r.id == room_id) else {
            return Err("Room not found".to_string());
        };
        let mut out = Vec::new();
        for p in &mut room.participants {
            p.working = false;
            if let Some(sid) = &p.orca_session_id {
                out.push(sid.clone());
            }
        }
        persist(&guard);
        out
    };
    for sid in sids {
        let _ = orca_rpc::cancel_session(&sid);
    }
    Ok(json!({ "ok": true }))
}

pub fn rename_room(room_id: &str, title: &str) -> Result<Value, String> {
    let clean = truncate_clean(title, 100);
    if clean.is_empty() {
        return Err("Empty title".to_string());
    }
    let mut guard = store().lock();
    let room = guard
        .iter_mut()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "Room not found".to_string())?;
    room.title = clean;
    persist(&guard);
    Ok(json!({ "ok": true }))
}

pub fn delete_room(room_id: &str) -> Result<Value, String> {
    let mut guard = store().lock();
    guard.retain(|r| r.id != room_id);
    persist(&guard);
    Ok(json!({ "ok": true }))
}

/// Promotes an existing live single-agent Orca session into a Multi-Agent Room by adding another agent!
pub fn promote_session_to_room(
    orca_id: &str,
    new_agent: ParticipantSpec,
) -> Result<Value, String> {
    let sid = sessions::parse_orca_session_id(orca_id)?;
    let detail = sessions::build_orca_detail(&sid)?;
    let orig_agent = detail
        .get("agent")
        .and_then(|v| v.as_str())
        .unwrap_or("codex")
        .to_string();
    let title = detail
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("Room")
        .to_string();
    let workspace = detail
        .get("workspace")
        .and_then(|v| v.as_str())
        .unwrap_or("~")
        .to_string();
    let ws_path = detail
        .get("workspacePath")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .unwrap_or_else(|| paths::home_dir().to_string_lossy().to_string());

    let mut messages = Vec::new();
    let mut assistant_cnt = 0usize;
    if let Some(items) = detail.get("items").and_then(|v| v.as_array()) {
        for it in items {
            if it.get("type").and_then(|v| v.as_str()) == Some("message") {
                let role = it.get("role").and_then(|v| v.as_str()).unwrap_or("user");
                if role == "assistant" {
                    assistant_cnt += 1;
                }
                messages.push(RoomMessage {
                    id: Uuid::new_v4().to_string(),
                    role: role.to_string(),
                    agent: if role == "assistant" {
                        Some(orig_agent.clone())
                    } else {
                        None
                    },
                    model: detail
                        .get("model")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    effort: detail
                        .get("effort")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string()),
                    text: it
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    at: it.get("at").and_then(|v| v.as_i64()).unwrap_or_else(now_ms),
                });
            }
        }
    }

    let now = now_ms();
    let room_id = format!("room:{}", Uuid::new_v4());
    let mut participants = vec![RoomParticipant {
        agent: orig_agent.clone(),
        model: detail
            .get("model")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        effort: detail
            .get("effort")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        orca_session_id: Some(sid),
        active: true,
        working: false,
        last_error: None,
        synced_assistant_count: assistant_cnt,
        last_seen_room_msg_idx: messages.len(),
    }];
    if new_agent.agent != orig_agent {
        participants.push(RoomParticipant {
            agent: new_agent.agent,
            model: new_agent.model.filter(|s| !s.trim().is_empty()),
            effort: new_agent.effort.filter(|s| !s.trim().is_empty()),
            orca_session_id: None,
            active: true,
            working: false,
            last_error: None,
            synced_assistant_count: 0,
            last_seen_room_msg_idx: 0,
        });
    }

    let room = Room {
        id: room_id.clone(),
        title,
        workspace,
        workspace_path: ws_path,
        created_at: now,
        updated_at: now,
        participants,
        messages,
    };

    {
        let mut guard = store().lock();
        guard.insert(0, room);
        persist(&guard);
    }

    Ok(json!({ "ok": true, "id": room_id }))
}
