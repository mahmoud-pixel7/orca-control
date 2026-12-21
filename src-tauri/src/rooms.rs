//! Persistent Multi-Agent Rooms with Synchronized Group-Chat Roundtable, Safe Lead Execution,
//! Parallel Review, Live In-Place Message Streaming, and Turn Queueing.
//!
//! - **Team mode (`mode == "team"`)**:
//!   - Every discussion round broadcasts in parallel to ALL active participants with full shared
//!     context from previous rounds (strictly read-only — no file edits during discussion).
//!   - Nobody starts a new round until EVERY active participant finishes their full reply.
//!   - After a discussion round finishes:
//!     - Interactive (default, `auto_execute == false`): pauses cleanly for the user to reply,
//!       trigger another synchronized discussion round (`discuss_round`), or start execution
//!       (`execute_lead`).
//!     - Auto-execute (`auto_execute == true`): automatically hands off to the Lead to implement
//!       alone, then runs ALL active advisors in parallel as read-only reviewers, looping back to
//!       the Lead for fixes up to `max_fix_rounds` (2) if concrete issues are found.
//! - **Direct mode (`mode == "parallel"`)**: Sends directly to whichever participants are toggled
//!   active, sharing full completed peer replies across turns.

use crate::limits::{agent_display_name, agent_monogram};
use crate::orca_rpc::{self, now_ms, truncate_clean};
use crate::paths;
use crate::prefs;
use crate::sessions;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use uuid::Uuid;

const DEFAULT_MAX_FIX_ROUNDS: u32 = 2;
const IDLE_NO_REPLY_TIMEOUT_MS: i64 = 65_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomParticipant {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    /// "lead" | "advisor"
    #[serde(default = "default_role_advisor")]
    pub role: String,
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
fn default_role_advisor() -> String {
    "advisor".to_string()
}
fn default_room_mode() -> String {
    "team".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomMessage {
    pub id: String,
    /// "user" | "assistant" | "note" | "stage"
    pub role: String,
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub stage: Option<String>,
    /// Index of this assistant message inside the participant's Orca history, used to stream
    /// updates in place so partially-streamed replies are NEVER frozen mid-sentence.
    #[serde(default)]
    pub source_idx: Option<usize>,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueuedRoomMessage {
    pub id: String,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkflow {
    pub run_id: String,
    pub user_task: String,
    /// "discussing" | "awaiting_user" | "executing" | "reviewing" | "fixing" | "done" | "cancelled"
    pub stage: String,
    #[serde(default)]
    pub round_num: u32,
    pub lead_agent: String,
    #[serde(default)]
    pub advisor_agents: Vec<String>,
    /// Index of the current reviewer when running sequential blind independent reviews
    #[serde(default)]
    pub review_idx: usize,
    /// Independent blind review outputs collected across reviewers in the current review cycle
    #[serde(default)]
    pub review_notes: Vec<(String, String)>,
    /// All agents currently expected to complete in THIS synchronized round (parallel!)
    #[serde(default)]
    pub waiting_agents: Vec<String>,
    /// Per-agent `synced_assistant_count` snapshot taken immediately before this round started
    #[serde(default)]
    pub baselines: HashMap<String, usize>,
    /// Message index in `room.messages` where the current round started
    #[serde(default)]
    pub round_start_msg_idx: usize,
    #[serde(default)]
    pub fix_round: u32,
    #[serde(default = "default_max_fix")]
    pub max_fix_rounds: u32,
    #[serde(default)]
    pub auto_execute: bool,
    #[serde(default)]
    pub execution_summary: String,
    #[serde(default)]
    pub started_at: i64,
    #[serde(default)]
    pub step_started_at: i64,
}

fn default_max_fix() -> u32 {
    DEFAULT_MAX_FIX_ROUNDS
}

impl TeamWorkflow {
    pub fn is_running(&self) -> bool {
        matches!(
            self.stage.as_str(),
            "discussing" | "executing" | "reviewing" | "fixing"
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Room {
    pub id: String,
    pub title: String,
    pub workspace: String,
    pub workspace_path: String,
    /// "team" | "parallel"
    #[serde(default = "default_room_mode")]
    pub mode: String,
    /// When true in Team mode, automatically executes & reviews after the discussion round.
    #[serde(default)]
    pub auto_execute: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub participants: Vec<RoomParticipant>,
    pub messages: Vec<RoomMessage>,
    #[serde(default)]
    pub queued_messages: Vec<QueuedRoomMessage>,
    #[serde(default)]
    pub workflow: Option<TeamWorkflow>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParticipantSpec {
    pub agent: String,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
}

static ROOMS_LOCK: OnceLock<Mutex<Vec<Room>>> = OnceLock::new();
static SYNC_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn rooms_file() -> PathBuf {
    paths::app_data_dir().join("rooms.json")
}

fn sync_guard() -> &'static Mutex<()> {
    SYNC_LOCK.get_or_init(|| Mutex::new(()))
}

fn ensure_single_lead(participants: &mut [RoomParticipant]) {
    if participants.is_empty() {
        return;
    }
    let lead_idx = participants
        .iter()
        .position(|p| p.role == "lead")
        .unwrap_or(0);
    for (i, p) in participants.iter_mut().enumerate() {
        p.role = if i == lead_idx {
            "lead".to_string()
        } else {
            "advisor".to_string()
        };
    }
}

fn store() -> &'static Mutex<Vec<Room>> {
    ROOMS_LOCK.get_or_init(|| {
        let mut loaded = std::fs::read_to_string(rooms_file())
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<Room>>(&s).ok())
            .unwrap_or_default();
        for r in &mut loaded {
            ensure_single_lead(&mut r.participants);
            // Backfill source_idx for legacy persisted messages so streaming updates match cleanly
            let mut per_agent_cnt: HashMap<String, usize> = HashMap::new();
            for m in &mut r.messages {
                if m.role == "assistant" {
                    if let Some(ref ag) = m.agent {
                        let c = per_agent_cnt.entry(ag.clone()).or_insert(0);
                        if m.source_idx.is_none() {
                            m.source_idx = Some(*c);
                        }
                        *c += 1;
                    }
                }
            }
        }
        Mutex::new(loaded)
    })
}

fn persist(rooms: &[Room]) {
    if let Ok(body) = serde_json::to_string_pretty(rooms) {
        let _ = std::fs::write(rooms_file(), body);
    }
}

/// Returns all underlying Orca session IDs currently owned by any Room so `sessions.rs` can hide
/// them from the top-level sidebar (preventing 4-agent rooms from showing up 5 times!).
pub fn all_room_orca_session_ids() -> HashSet<String> {
    let guard = store().lock();
    let mut ids = HashSet::new();
    for r in guard.iter() {
        for p in &r.participants {
            if let Some(ref sid) = p.orca_session_id {
                ids.insert(sid.clone());
            }
        }
    }
    ids
}

/// Returns lowercased room titles + timestamps so archive deduplication can also filter out
/// local JSONL mirrors of internal room participant threads.
pub fn all_room_titles() -> Vec<(String, i64)> {
    let guard = store().lock();
    guard
        .iter()
        .map(|r| (r.title.trim().to_lowercase(), r.created_at))
        .collect()
}

pub fn list_rooms_summary() -> Vec<Value> {
    let rooms = store().lock().clone();
    let mut out: Vec<Value> = rooms
        .into_iter()
        .map(|r| {
            let wf_running = r.workflow.as_ref().map(|w| w.is_running()).unwrap_or(false);
            let working = wf_running || r.participants.iter().any(|p| p.working);
            let primary_agent = r
                .participants
                .iter()
                .find(|p| p.role == "lead")
                .or_else(|| r.participants.first())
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
                "roomMode": r.mode,
                "autoExecute": r.auto_execute,
                "workflowStage": r.workflow.as_ref().filter(|w| w.is_running()).map(|w| w.stage.clone()),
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
    mode: Option<String>,
    auto_execute: Option<bool>,
) -> Result<Value, String> {
    let prompt_clean = prompt.trim().to_string();
    if prompt_clean.is_empty() {
        return Err("EMPTY_PROMPT".to_string());
    }
    if participants.is_empty() {
        return Err("NO_AGENTS_SELECTED".to_string());
    }

    let ws_raw = match workspace.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(w) => paths::expand_workspace_path(w),
        None => paths::home_dir(),
    };
    let ws_path = paths::clean_windows_path(&ws_raw);
    let _ = sessions::ensure_orca_workspace(&ws_path)?;
    let ws_full = ws_path.to_string_lossy().to_string();
    let ws_label = paths::path_label(&ws_full);
    crate::prefs::remember_workspace(&ws_full);

    let room_mode = match mode.as_deref().map(|s| s.trim()) {
        Some("parallel") => "parallel".to_string(),
        Some("team") => "team".to_string(),
        _ => {
            if participants.len() >= 2 {
                "team".to_string()
            } else {
                "parallel".to_string()
            }
        }
    };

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
        let role = match spec.role.as_deref() {
            Some("lead") => "lead".to_string(),
            _ => "advisor".to_string(),
        };
        room_parts.push(RoomParticipant {
            agent: spec.agent,
            model: spec.model.filter(|s| !s.trim().is_empty()),
            effort: spec.effort.filter(|s| !s.trim().is_empty()),
            role,
            orca_session_id: None,
            active: true,
            working: false,
            last_error: None,
            synced_assistant_count: 0,
            last_seen_room_msg_idx: 0,
        });
    }
    ensure_single_lead(&mut room_parts);

    let room = Room {
        id: room_id.clone(),
        title: truncate_clean(&prompt_clean, 90),
        workspace: ws_label,
        workspace_path: ws_full,
        mode: room_mode.clone(),
        auto_execute: auto_execute.unwrap_or(false),
        created_at: now,
        updated_at: now,
        participants: room_parts,
        messages: vec![RoomMessage {
            id: Uuid::new_v4().to_string(),
            role: "user".into(),
            agent: None,
            model: None,
            effort: None,
            stage: None,
            source_idx: None,
            text: prompt_clean.clone(),
            at: now,
        }],
        queued_messages: Vec::new(),
        workflow: None,
    };

    {
        let mut guard = store().lock();
        guard.insert(0, room);
        persist(&guard);
    }

    if room_mode == "team" {
        start_discussion_round(&room_id, &prompt_clean, false);
    } else {
        dispatch_direct_turn(&room_id, &prompt_clean, None);
    }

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

    enum DispatchAction {
        Queued,
        TeamDiscuss,
        Direct(Option<Vec<String>>),
    }

    let action = {
        let mut guard = store().lock();
        let room = guard
            .iter_mut()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "Room not found".to_string())?;

        let busy = room.workflow.as_ref().map(|w| w.is_running()).unwrap_or(false)
            || room.participants.iter().any(|p| p.working);

        if busy && target_agents.is_none() {
            room.queued_messages.push(QueuedRoomMessage {
                id: Uuid::new_v4().to_string(),
                text: text_clean.clone(),
                at: now,
            });
            persist(&guard);
            DispatchAction::Queued
        } else {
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
                stage: None,
                source_idx: None,
                text: text_clean.clone(),
                at: now,
            });
            room.updated_at = now;

            if room.mode == "team" && explicit.is_none() {
                persist(&guard);
                DispatchAction::TeamDiscuss
            } else {
                if let Some(ref mut wf) = room.workflow {
                    if wf.is_running() {
                        wf.stage = "cancelled".to_string();
                        wf.waiting_agents.clear();
                    }
                }
                persist(&guard);
                DispatchAction::Direct(explicit)
            }
        }
    };

    match action {
        DispatchAction::Queued => Ok(json!({ "ok": true, "id": room_id, "queued": true })),
        DispatchAction::TeamDiscuss => {
            start_discussion_round(room_id, &text_clean, false);
            Ok(json!({ "ok": true, "id": room_id, "queued": false }))
        }
        DispatchAction::Direct(explicit) => {
            dispatch_direct_turn(room_id, &text_clean, explicit);
            Ok(json!({ "ok": true, "id": room_id, "queued": false }))
        }
    }
}

pub fn cancel_queued_message(room_id: &str, msg_id: &str) -> Result<Value, String> {
    let mut guard = store().lock();
    let room = guard
        .iter_mut()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "Room not found".to_string())?;
    room.queued_messages.retain(|q| q.id != msg_id);
    persist(&guard);
    Ok(json!({ "ok": true }))
}

/// Triggers another synchronized roundtable discussion round where ALL active agents see EVERY
/// other agent's complete reply from the round that just finished and respond in parallel.
pub fn trigger_discuss_round(room_id: &str) -> Result<Value, String> {
    let task = {
        let guard = store().lock();
        let room = guard
            .iter()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "Room not found".to_string())?;
        if room.workflow.as_ref().map(|w| w.is_running()).unwrap_or(false)
            || room.participants.iter().any(|p| p.working)
        {
            return Err("Room is currently busy".to_string());
        }
        room.workflow
            .as_ref()
            .map(|w| w.user_task.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                room.messages
                    .iter()
                    .rev()
                    .find(|m| m.role == "user")
                    .map(|m| m.text.clone())
            })
            .unwrap_or_else(|| room.title.clone())
    };
    start_discussion_round(room_id, &task, true);
    Ok(json!({ "ok": true }))
}

/// Starts Execution on the Lead ONLY (after discussion), followed automatically by Parallel Review
/// across all active advisors!
pub fn trigger_execute_lead(room_id: &str) -> Result<Value, String> {
    {
        let guard = store().lock();
        let room = guard
            .iter()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "Room not found".to_string())?;
        if room.workflow.as_ref().map(|w| w.is_running()).unwrap_or(false)
            || room.participants.iter().any(|p| p.working)
        {
            return Err("Room is currently busy".to_string());
        }
    }
    start_lead_execution(room_id);
    Ok(json!({ "ok": true }))
}

// ---------------------------------------------------------------------------
// Prompt Builders & Shared Peer Context
// ---------------------------------------------------------------------------

fn roster_summary(participants: &[RoomParticipant]) -> String {
    participants
        .iter()
        .filter(|p| p.active)
        .map(|p| {
            let role_lbl = if p.role == "lead" { "Lead" } else { "Advisor/Reviewer" };
            format!("{} ({})", agent_display_name(&p.agent), role_lbl)
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn unseen_peer_replies(room: &Room, agent_id: &str, since_idx: usize) -> String {
    let mut blocks = Vec::new();
    for m in room.messages.iter().skip(since_idx) {
        if m.role == "assistant" {
            if let Some(ref a) = m.agent {
                if a != agent_id && !m.text.trim().is_empty() {
                    blocks.push(format!(
                        "[{}]:\n{}",
                        agent_display_name(a),
                        truncate_clean(&m.text, 2200)
                    ));
                }
            }
        }
    }
    blocks.join("\n\n")
}

fn build_roundtable_prompt(
    room: &Room,
    p: &RoomParticipant,
    user_text: &str,
    peer_reply_round: bool,
) -> String {
    let roster = roster_summary(&room.participants);
    let my_name = agent_display_name(&p.agent);
    let my_role = if p.role == "lead" {
        "Lead (sole editor once the team moves to execution)"
    } else {
        "Advisor & Reviewer (strictly read-only)"
    };
    let peer_ctx = unseen_peer_replies(room, &p.agent, p.last_seen_room_msg_idx);

    let mut out = format!(
        "[Team Room — Synchronized Discussion (READ-ONLY — DO NOT EDIT ANY FILES)]\n\
Room members: {roster}\n\
Your identity: {my_name} — {my_role}\n\
All members are replying to this round in parallel, and nobody starts the next round until everyone finishes.\n\
Do NOT modify, create, or delete any project files during discussion rounds.\n"
    );
    if !peer_ctx.is_empty() {
        out.push_str(&format!(
            "\n[Other members' replies from the previous round]\n{peer_ctx}\n"
        ));
    }
    if peer_reply_round {
        out.push_str("\n[Instruction]\nRespond directly to your teammates' points above, resolve disagreements or refine the plan, and keep your reply concise and concrete.");
    } else {
        out.push_str(&format!("\n[User message]\n{user_text}"));
    }
    out
}

fn build_execute_prompt(room: &Room, lead: &RoomParticipant, task: &str) -> String {
    let peer_ctx = unseen_peer_replies(room, &lead.agent, lead.last_seen_room_msg_idx);
    let mut out = String::from(
        "[Team Room — Execution Stage (Lead Only)]\n\
You are the Lead Engineer and the ONLY member editing files in this workspace.\n\
Review the team discussion below, make the final decision, implement the complete solution cleanly, verify your work, and summarize clearly what you changed and verified.\n",
    );
    if !peer_ctx.is_empty() {
        out.push_str(&format!("\n[Team Discussion & Feedback]\n{peer_ctx}\n"));
    }
    out.push_str(&format!("\n[Task]\n{task}"));
    out
}

fn build_review_prompt(task: &str, lead_name: &str, summary: &str, round: u32) -> String {
    let round_tag = if round == 0 {
        "Independent Blind Review".to_string()
    } else {
        format!("Independent Re-review after Fixes (Round {round})")
    };
    format!(
        "[Team Room — {round_tag} (STRICTLY READ-ONLY — DO NOT EDIT ANY FILES)]\n\
You are performing a completely independent, blind review of {lead_name}'s work. You have not seen any other reviewer's findings, and they will not see yours.\n\
1. Inspect the actual workspace changes and run your own targeted verification (build, tests, browser or emulator check as appropriate) without modifying any project files.\n\
2. Check for real bugs, regressions, edge cases, or missed requirements.\n\
3. End your reply on its own final line with EXACTLY one verdict:\n\
VERDICT: APPROVED\n\
or\n\
VERDICT: CHANGES_NEEDED\n\n\
[Task]\n{task}\n\n\
[Lead's Summary ({lead_name})]\n{}",
        truncate_clean(summary, 3200)
    )
}

fn build_fix_prompt(review_notes: &[(String, String)], round: u32, max_rounds: u32) -> String {
    let notes_block = review_notes
        .iter()
        .map(|(a, txt)| format!("[{}]:\n{}", agent_display_name(a), truncate_clean(txt, 2400)))
        .collect::<Vec<_>>()
        .join("\n\n");
    format!(
        "[Team Room — Fix Review Feedback ({round}/{max_rounds})]\n\
Fix the concrete issues raised by the reviewers below, verify your changes, and summarize what you fixed.\n\n\
[Reviewers' Feedback]\n{notes_block}"
    )
}

pub fn review_needs_changes(text: &str) -> bool {
    for line in text.lines().rev() {
        let up = line.trim().to_ascii_uppercase();
        if up.contains("VERDICT:") || up.starts_with("VERDICT ") {
            if up.contains("CHANGES_NEEDED") || up.contains("CHANGES NEEDED") || up.contains("REJECT")
            {
                return true;
            }
            if up.contains("APPROVED") || up.contains("PASS") || up.contains("LGTM") {
                return false;
            }
        }
    }
    let low = text.to_ascii_lowercase();
    if low.contains("verdict: approved")
        || low.contains("looks good to me")
        || low.contains("no issues found")
    {
        return false;
    }
    low.contains("changes_needed") || low.contains("must be fixed") || low.contains("critical bug")
}

fn push_stage_message(room: &mut Room, stage: &str, agent: Option<&str>, text: String) {
    let now = now_ms();
    room.messages.push(RoomMessage {
        id: Uuid::new_v4().to_string(),
        role: "stage".into(),
        agent: agent.map(|s| s.to_string()),
        model: None,
        effort: None,
        stage: Some(stage.to_string()),
        source_idx: None,
        text,
        at: now,
    });
    room.updated_at = now;
}

// ---------------------------------------------------------------------------
// Synchronized Round Starters
// ---------------------------------------------------------------------------

/// Starts a synchronized parallel roundtable across ALL active participants!
fn start_discussion_round(room_id: &str, user_text: &str, peer_reply_round: bool) {
    let dispatches: Vec<(String, String, String)> = {
        let mut guard = store().lock();
        let Some(room) = guard.iter_mut().find(|r| r.id == room_id) else {
            return;
        };
        ensure_single_lead(&mut room.participants);
        let lead_agent = room
            .participants
            .iter()
            .find(|p| p.role == "lead")
            .map(|p| p.agent.clone())
            .unwrap_or_else(|| "codex".into());
        let active_agents: Vec<String> = room
            .participants
            .iter()
            .filter(|p| p.active)
            .map(|p| p.agent.clone())
            .collect();
        if active_agents.is_empty() {
            return;
        }
        let advisor_agents: Vec<String> = active_agents
            .iter()
            .filter(|a| *a != &lead_agent)
            .cloned()
            .collect();

        let prev_round = room.workflow.as_ref().map(|w| w.round_num).unwrap_or(0);
        let round_num = if peer_reply_round { prev_round + 1 } else { 1 };
        let run_id = Uuid::new_v4().to_string();
        let now = now_ms();

        // Build prompts BEFORE mutating last_seen_room_msg_idx so everyone sees previous round's replies!
        let snapshot_room = room.clone();
        let mut baselines = HashMap::new();
        let mut out = Vec::new();
        for p in &snapshot_room.participants {
            if !p.active {
                continue;
            }
            baselines.insert(p.agent.clone(), p.synced_assistant_count);
            let prompt = build_roundtable_prompt(&snapshot_room, p, user_text, peer_reply_round);
            out.push((p.agent.clone(), prompt, run_id.clone()));
        }

        let msg_count_now = room.messages.len();
        push_stage_message(
            room,
            "discussing",
            None,
            if round_num > 1 {
                format!("#{round_num}")
            } else {
                String::new()
            },
        );
        let round_start_idx = room.messages.len();

        for p in &mut room.participants {
            if p.active {
                p.working = true;
                p.last_error = None;
                p.last_seen_room_msg_idx = msg_count_now;
            } else {
                p.working = false;
            }
        }

        room.workflow = Some(TeamWorkflow {
            run_id,
            user_task: user_text.to_string(),
            stage: "discussing".to_string(),
            round_num,
            lead_agent,
            advisor_agents,
            review_idx: 0,
            review_notes: Vec::new(),
            waiting_agents: active_agents,
            baselines,
            round_start_msg_idx: round_start_idx,
            fix_round: 0,
            max_fix_rounds: DEFAULT_MAX_FIX_ROUNDS,
            auto_execute: room.auto_execute,
            execution_summary: String::new(),
            started_at: now,
            step_started_at: now,
        });
        persist(&guard);
        out
    };

    for (agent, prompt, run_id) in dispatches {
        dispatch_single_participant(room_id, &agent, &prompt, Some(run_id));
    }
}

/// Starts Execution on the Lead ONLY (sole file writer), then advances automatically to Parallel Review.
fn start_lead_execution(room_id: &str) {
    let dispatch = {
        let mut guard = store().lock();
        let Some(room) = guard.iter_mut().find(|r| r.id == room_id) else {
            return;
        };
        ensure_single_lead(&mut room.participants);
        let Some(lead) = room.participants.iter().find(|p| p.role == "lead").cloned() else {
            return;
        };
        let advisors: Vec<String> = room
            .participants
            .iter()
            .filter(|p| p.agent != lead.agent && p.active)
            .map(|p| p.agent.clone())
            .collect();
        let task = room
            .workflow
            .as_ref()
            .map(|w| w.user_task.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                room.messages
                    .iter()
                    .rev()
                    .find(|m| m.role == "user")
                    .map(|m| m.text.clone())
            })
            .unwrap_or_else(|| room.title.clone());

        let snapshot = room.clone();
        let prompt = build_execute_prompt(&snapshot, &lead, &task);
        let msg_count_now = room.messages.len();
        let run_id = Uuid::new_v4().to_string();
        let now = now_ms();

        let mut baselines = HashMap::new();
        baselines.insert(lead.agent.clone(), lead.synced_assistant_count);

        push_stage_message(
            room,
            "executing",
            Some(&lead.agent),
            agent_display_name(&lead.agent),
        );
        let round_start_idx = room.messages.len();

        for p in &mut room.participants {
            if p.agent == lead.agent {
                p.working = true;
                p.last_error = None;
                p.last_seen_room_msg_idx = msg_count_now;
            } else {
                p.working = false;
            }
        }

        room.workflow = Some(TeamWorkflow {
            run_id: run_id.clone(),
            user_task: task,
            stage: "executing".to_string(),
            round_num: room.workflow.as_ref().map(|w| w.round_num).unwrap_or(1),
            lead_agent: lead.agent.clone(),
            advisor_agents: advisors,
            review_idx: 0,
            review_notes: Vec::new(),
            waiting_agents: vec![lead.agent.clone()],
            baselines,
            round_start_msg_idx: round_start_idx,
            fix_round: 0,
            max_fix_rounds: DEFAULT_MAX_FIX_ROUNDS,
            auto_execute: room.auto_execute,
            execution_summary: String::new(),
            started_at: now,
            step_started_at: now,
        });
        persist(&guard);
        Some((lead.agent, prompt, run_id))
    };

    if let Some((lead_agent, prompt, run_id)) = dispatch {
        dispatch_single_participant(room_id, &lead_agent, &prompt, Some(run_id));
    }
}

fn dispatch_direct_turn(room_id: &str, user_text: &str, target_agents: Option<Vec<String>>) {
    let dispatches: Vec<(String, String)> = {
        let mut guard = store().lock();
        let Some(room) = guard.iter_mut().find(|r| r.id == room_id) else {
            return;
        };
        let snapshot = room.clone();
        let msg_count_now = room.messages.len();
        let mut out = Vec::new();
        for p in &mut room.participants {
            let targeted = match &target_agents {
                Some(list) => list.iter().any(|a| a == &p.agent),
                None => p.active,
            };
            if !targeted {
                continue;
            }
            let peer_ctx = unseen_peer_replies(&snapshot, &p.agent, p.last_seen_room_msg_idx);
            let full_prompt = if peer_ctx.is_empty() {
                user_text.to_string()
            } else {
                format!(
                    "[Shared room context from other agents]\n{peer_ctx}\n\n[User message]\n{user_text}"
                )
            };
            p.working = true;
            p.last_error = None;
            p.last_seen_room_msg_idx = msg_count_now;
            out.push((p.agent.clone(), full_prompt));
        }
        persist(&guard);
        out
    };

    for (agent, prompt) in dispatches {
        dispatch_single_participant(room_id, &agent, &prompt, None);
    }
}

fn dispatch_single_participant(
    room_id: &str,
    agent_id: &str,
    prompt_text: &str,
    expected_run_id: Option<String>,
) {
    let info = {
        let guard = store().lock();
        let Some(room) = guard.iter().find(|r| r.id == room_id) else {
            return;
        };
        let Some(p) = room.participants.iter().find(|x| x.agent == agent_id) else {
            return;
        };
        (
            room.workspace_path.clone(),
            p.model.clone(),
            p.effort.clone(),
            p.orca_session_id.clone(),
        )
    };

    let (ws, model, effort, existing_sid) = info;
    let rid = room_id.to_string();
    let agent = agent_id.to_string();
    let prompt = prompt_text.to_string();

    std::thread::spawn(move || {
        let outcome = match existing_sid {
            None => sessions::launch_orca_session(
                &agent,
                Some(&ws),
                &prompt,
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
                &prompt,
                Some(&agent),
                model.as_deref(),
                effort.as_deref(),
            )
            .map(|_| Some(sid)),
        };

        let mut guard = store().lock();
        if let Some(r) = guard.iter_mut().find(|r| r.id == rid) {
            if let Some(part) = r.participants.iter_mut().find(|x| x.agent == agent) {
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
                            stage: None,
                            source_idx: None,
                            text: format!("{}: {e}", agent_display_name(&agent)),
                            at: now_ms(),
                        });
                    }
                }
            }
            let _ = expected_run_id;
            persist(&guard);
        }
    });
}

// ---------------------------------------------------------------------------
// Live In-Place Streaming Sync (ZERO Cut-Off Replies!)
// ---------------------------------------------------------------------------

/// Merges live assistant messages for `agent` into `room.messages` IN PLACE by `source_idx`,
/// updating any streaming reply live as it grows until Orca finishes the turn!
fn apply_live_assistant_messages(
    room: &mut Room,
    agent: &str,
    assistant_msgs: &[(String, i64)],
    working: bool,
) -> bool {
    let mut changed = false;
    let Some(part_idx) = room.participants.iter().position(|x| x.agent == agent) else {
        return false;
    };
    let model = room.participants[part_idx].model.clone();
    let effort = room.participants[part_idx].effort.clone();
    let prev_synced = room.participants[part_idx].synced_assistant_count;

    // 1. Update any existing messages in place AND append any newly arrived messages
    for (idx, (txt, at)) in assistant_msgs.iter().enumerate() {
        if let Some(existing) = room.messages.iter_mut().find(|m| {
            m.role == "assistant"
                && m.agent.as_deref() == Some(agent)
                && m.source_idx == Some(idx)
        }) {
            if !txt.is_empty() && existing.text != *txt {
                existing.text = txt.clone();
                existing.at = existing.at.max(*at);
                room.updated_at = room.updated_at.max(*at);
                changed = true;
            }
        } else if idx >= prev_synced {
            room.messages.push(RoomMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".into(),
                agent: Some(agent.to_string()),
                model: model.clone(),
                effort: effort.clone(),
                stage: None,
                source_idx: Some(idx),
                text: txt.clone(),
                at: *at,
            });
            room.updated_at = room.updated_at.max(*at);
            changed = true;
        }
    }

    let part = &mut room.participants[part_idx];
    if assistant_msgs.len() > part.synced_assistant_count {
        part.synced_assistant_count = assistant_msgs.len();
        changed = true;
    }
    if part.working != working {
        // Keep `working = true` briefly right after dispatch until Orca acknowledges or reply arrives
        if working || assistant_msgs.len() > prev_synced || (now_ms() - room.updated_at > 12_000) {
            part.working = working;
            changed = true;
        }
    }
    changed
}

fn sync_room_sessions(room_id: &str) -> Result<(Room, Vec<Value>), String> {
    let _sync = sync_guard().lock();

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

            let assistant_msgs: Vec<(String, i64)> = items
                .iter()
                .filter(|it| {
                    it.get("type").and_then(|v| v.as_str()) == Some("message")
                        && it.get("role").and_then(|v| v.as_str()) == Some("assistant")
                })
                .map(|m| {
                    let txt = m
                        .get("text")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let at = m.get("at").and_then(|v| v.as_i64()).unwrap_or_else(now_ms);
                    (txt, at)
                })
                .collect();

            if apply_live_assistant_messages(room, &agent, &assistant_msgs, working) {
                changed = true;
            }
        }

        let result_room = room.clone();
        if changed {
            persist(&guard);
        }
        result_room
    };

    Ok((updated_room, pending_prompts))
}

fn agent_round_reply(room: &Room, agent_id: &str, since_idx: usize) -> String {
    let parts: Vec<&str> = room
        .messages
        .iter()
        .skip(since_idx)
        .filter(|m| m.role == "assistant" && m.agent.as_deref() == Some(agent_id))
        .map(|m| m.text.trim())
        .filter(|s| !s.is_empty())
        .collect();
    parts.join("\n\n")
}

/// Checks if a running synchronized round has finished across ALL `waiting_agents`, advances
/// cleanly to the next stage (or pauses for user / drains queued messages!).
fn step_room_orchestrator(room_id: &str, app: &AppHandle) {
    let Ok((synced, pending)) = sync_room_sessions(room_id) else {
        return;
    };
    if !pending.is_empty() {
        return;
    }

    // Direct mode queue drain once all participants become idle
    if synced.mode != "team" {
        let any_working = synced.participants.iter().any(|p| p.working);
        if !any_working && !synced.queued_messages.is_empty() {
            if let Some(next_q) = pop_next_queued(room_id) {
                dispatch_direct_turn(room_id, &next_q.text, None);
                let _ = app.emit("room-updated", json!({ "roomId": room_id }));
            }
        }
        return;
    }

    let Some(wf) = synced.workflow.clone() else {
        // Idle team room with queued messages? Drain!
        let any_working = synced.participants.iter().any(|p| p.working);
        if !any_working && !synced.queued_messages.is_empty() {
            if let Some(next_q) = pop_next_queued(room_id) {
                start_discussion_round(room_id, &next_q.text, false);
                let _ = app.emit("room-updated", json!({ "roomId": room_id }));
            }
        }
        return;
    };

    if !wf.is_running() {
        if !synced.queued_messages.is_empty() && !synced.participants.iter().any(|p| p.working) {
            if let Some(next_q) = pop_next_queued(room_id) {
                start_discussion_round(room_id, &next_q.text, false);
                let _ = app.emit("room-updated", json!({ "roomId": room_id }));
            }
        }
        return;
    }

    // Verify ALL waiting agents in this synchronized round have 100% finished!
    let elapsed = now_ms() - wf.step_started_at;
    for ag in &wf.waiting_agents {
        let Some(p) = synced.participants.iter().find(|x| &x.agent == ag) else {
            continue;
        };
        if p.last_error.is_some() {
            // Failed agent is considered settled so it doesn't stall the entire room
            continue;
        }
        if p.working || p.orca_session_id.is_none() {
            return;
        }
        let baseline = wf.baselines.get(ag).copied().unwrap_or(0);
        if p.synced_assistant_count <= baseline && elapsed < IDLE_NO_REPLY_TIMEOUT_MS {
            return;
        }
    }

    // Every participant in the round has FINISHED their complete reply!
    // Check if there is a queued user message waiting to interrupt/follow up right after discussion
    if wf.stage == "discussing" && !synced.queued_messages.is_empty() {
        if let Some(next_q) = pop_next_queued(room_id) {
            start_discussion_round(room_id, &next_q.text, false);
            let _ = app.emit("room-updated", json!({ "roomId": room_id }));
            return;
        }
    }

    let mut parallel_dispatches: Vec<(String, String, String)> = Vec::new();
    let mut kick_lead_exec = false;
    let mut notify_done: Option<bool> = None;

    {
        let mut guard = store().lock();
        let Some(room) = guard.iter_mut().find(|r| r.id == room_id) else {
            return;
        };
        let Some(mut w) = room.workflow.take() else {
            return;
        };
        if w.run_id != wf.run_id || !w.is_running() {
            room.workflow = Some(w);
            return;
        }

        let now = now_ms();
        let lead_agent = w.lead_agent.clone();
        let lead_name = agent_display_name(&lead_agent);
        let run_id = w.run_id.clone();

        match w.stage.as_str() {
            "discussing" => {
                if w.auto_execute || room.auto_execute {
                    // Auto-execute ON -> immediately move to Lead Execution
                    kick_lead_exec = true;
                } else {
                    // Default interactive mode -> pause cleanly & wait for user!
                    w.stage = "awaiting_user".to_string();
                    w.waiting_agents.clear();
                }
            }
            "executing" | "fixing" => {
                let summary = agent_round_reply(&synced, &lead_agent, w.round_start_msg_idx);
                w.execution_summary = summary.clone();
                let advisors: Vec<String> = room
                    .participants
                    .iter()
                    .filter(|p| p.agent != lead_agent && p.active)
                    .map(|p| p.agent.clone())
                    .collect();

                if advisors.is_empty() {
                    w.stage = "done".to_string();
                    w.waiting_agents.clear();
                    push_stage_message(room, "completed", None, String::new());
                    notify_done = Some(true);
                } else {
                    // Run reviewers ONE AT A TIME and 100% BLIND to each other's reviews so heavy
                    // verification (tests, browsers, emulators) never collides or overloads the PC!
                    let first_rev = advisors[0].clone();
                    let msg_count_now = room.messages.len();
                    let prompt =
                        build_review_prompt(&w.user_task, &lead_name, &summary, w.fix_round);
                    let mut baselines = HashMap::new();
                    for p in &mut room.participants {
                        if p.agent == first_rev {
                            baselines.insert(p.agent.clone(), p.synced_assistant_count);
                            p.working = true;
                            p.last_error = None;
                            p.last_seen_room_msg_idx = msg_count_now;
                            parallel_dispatches.push((p.agent.clone(), prompt.clone(), run_id.clone()));
                        } else {
                            p.working = false;
                        }
                    }
                    push_stage_message(
                        room,
                        "reviewing",
                        Some(&first_rev),
                        agent_display_name(&first_rev),
                    );
                    let round_start = room.messages.len();
                    w.stage = "reviewing".to_string();
                    w.advisor_agents = advisors;
                    w.review_idx = 0;
                    w.review_notes.clear();
                    w.waiting_agents = vec![first_rev];
                    w.baselines = baselines;
                    w.round_start_msg_idx = round_start;
                    w.step_started_at = now;
                }
            }
            "reviewing" => {
                // Capture the current blind reviewer's independent audit
                if let Some(cur_rev) = w.waiting_agents.first().cloned() {
                    let txt = agent_round_reply(&synced, &cur_rev, w.round_start_msg_idx);
                    if !txt.is_empty() {
                        w.review_notes.push((cur_rev, txt));
                    }
                }
                w.review_idx += 1;

                if let Some(next_rev) = w.advisor_agents.get(w.review_idx).cloned() {
                    // Launch the NEXT blind reviewer sequentially — gets ONLY the Lead's summary,
                    // never seeing earlier reviewers' opinions!
                    let msg_count_now = room.messages.len();
                    let prompt = build_review_prompt(
                        &w.user_task,
                        &lead_name,
                        &w.execution_summary,
                        w.fix_round,
                    );
                    let mut baselines = HashMap::new();
                    for p in &mut room.participants {
                        if p.agent == next_rev {
                            baselines.insert(p.agent.clone(), p.synced_assistant_count);
                            p.working = true;
                            p.last_error = None;
                            p.last_seen_room_msg_idx = msg_count_now;
                            parallel_dispatches.push((p.agent.clone(), prompt.clone(), run_id.clone()));
                        } else {
                            p.working = false;
                        }
                    }
                    push_stage_message(
                        room,
                        "reviewing",
                        Some(&next_rev),
                        agent_display_name(&next_rev),
                    );
                    let round_start = room.messages.len();
                    w.waiting_agents = vec![next_rev];
                    w.baselines = baselines;
                    w.round_start_msg_idx = round_start;
                    w.step_started_at = now;
                } else {
                    // All blind reviewers have finished independently — combine verdicts!
                    let needs_fix = w
                        .review_notes
                        .iter()
                        .any(|(_, txt)| review_needs_changes(txt));

                    if !needs_fix {
                        w.stage = "done".to_string();
                        w.waiting_agents.clear();
                        // Advance every participant's seen pointer cleanly past completed reviews
                        let done_idx = room.messages.len();
                        for p in &mut room.participants {
                            p.last_seen_room_msg_idx = done_idx;
                        }
                        push_stage_message(room, "approved", None, String::new());
                        notify_done = Some(true);
                    } else if w.fix_round < w.max_fix_rounds {
                        w.fix_round += 1;
                        let msg_count_now = room.messages.len();
                        let prompt =
                            build_fix_prompt(&w.review_notes, w.fix_round, w.max_fix_rounds);
                        let mut baselines = HashMap::new();
                        for p in &mut room.participants {
                            if p.agent == lead_agent {
                                baselines.insert(p.agent.clone(), p.synced_assistant_count);
                                p.working = true;
                                p.last_error = None;
                                p.last_seen_room_msg_idx = msg_count_now;
                                parallel_dispatches.push((
                                    p.agent.clone(),
                                    prompt.clone(),
                                    run_id.clone(),
                                ));
                            } else {
                                p.working = false;
                            }
                        }
                        let round_lbl = format!("{lead_name} ({}/{})", w.fix_round, w.max_fix_rounds);
                        push_stage_message(room, "fixing", Some(&lead_agent), round_lbl);
                        let round_start = room.messages.len();
                        w.stage = "fixing".to_string();
                        w.waiting_agents = vec![lead_agent];
                        w.baselines = baselines;
                        w.round_start_msg_idx = round_start;
                        w.step_started_at = now;
                    } else {
                        w.stage = "done".to_string();
                        w.waiting_agents.clear();
                        let done_idx = room.messages.len();
                        for p in &mut room.participants {
                            p.last_seen_room_msg_idx = done_idx;
                        }
                        push_stage_message(room, "completed", None, String::new());
                        notify_done = Some(false);
                    }
                }
            }
            _ => {}
        }

        room.workflow = Some(w);
        persist(&guard);
    }

    if kick_lead_exec {
        start_lead_execution(room_id);
    }

    for (agent, prompt, run_id) in parallel_dispatches {
        dispatch_single_participant(room_id, &agent, &prompt, Some(run_id));
    }

    let _ = app.emit("room-updated", json!({ "roomId": room_id }));

    if let Some(approved) = notify_done {
        let p = prefs::get_prefs();
        if p.notifications {
            let (title, body) = if p.lang == "ar" {
                if approved {
                    ("اكتملت مهمة الفريق", "انتهى التنفيذ واعتمدت المراجعة بنجاح.")
                } else {
                    ("انتهت جولات الفريق", "انتهت جولات التنفيذ والمراجعة، راجع النتيجة.")
                }
            } else if approved {
                ("Team task completed", "Implementation finished and review approved.")
            } else {
                ("Team rounds finished", "Execution and review rounds finished.")
            };
            let _ = app.notification().builder().title(title).body(body).show();
        }
    }
}

fn pop_next_queued(room_id: &str) -> Option<QueuedRoomMessage> {
    let mut guard = store().lock();
    let room = guard.iter_mut().find(|r| r.id == room_id)?;
    if room.queued_messages.is_empty() {
        return None;
    }
    let next = room.queued_messages.remove(0);
    let now = now_ms();
    room.messages.push(RoomMessage {
        id: Uuid::new_v4().to_string(),
        role: "user".into(),
        agent: None,
        model: None,
        effort: None,
        stage: None,
        source_idx: None,
        text: next.text.clone(),
        at: now,
    });
    room.updated_at = now;
    persist(&guard);
    Some(next)
}

/// Lightweight background driver advancing active Team Mode rounds and queued room turns.
pub fn spawn_team_watcher(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(1500));
        let active_room_ids: Vec<String> = {
            let guard = store().lock();
            guard
                .iter()
                .filter(|r| {
                    r.workflow.as_ref().map(|w| w.is_running()).unwrap_or(false)
                        || r.participants.iter().any(|p| p.working)
                        || !r.queued_messages.is_empty()
                })
                .map(|r| r.id.clone())
                .collect()
        };
        if active_room_ids.is_empty() {
            continue;
        }
        if !paths::orca_runtime_json().is_file() {
            continue;
        }
        for rid in active_room_ids {
            step_room_orchestrator(&rid, &app);
        }
    });
}

// ---------------------------------------------------------------------------
// Room Queries & Mutations
// ---------------------------------------------------------------------------

pub fn get_room_detail(room_id: &str) -> Result<Value, String> {
    let (updated_room, pending_prompts) = sync_room_sessions(room_id)?;

    let wf_running = updated_room
        .workflow
        .as_ref()
        .map(|w| w.is_running())
        .unwrap_or(false);
    let working_any = wf_running || updated_room.participants.iter().any(|p| p.working);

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
            } else if m.role == "stage" {
                json!({
                    "type": "stage",
                    "stage": m.stage,
                    "agent": m.agent,
                    "agentName": m.agent.as_deref().map(agent_display_name),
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
                "role": p.role,
                "model": p.model,
                "effort": p.effort,
                "orcaSessionId": p.orca_session_id,
                "active": p.active,
                "working": p.working,
                "lastError": p.last_error,
            })
        })
        .collect();

    let workflow_out = updated_room.workflow.as_ref().map(|w| {
        let waiting_names: Vec<String> = w
            .waiting_agents
            .iter()
            .filter(|ag| {
                updated_room
                    .participants
                    .iter()
                    .find(|p| &p.agent == *ag)
                    .map(|p| p.working)
                    .unwrap_or(false)
            })
            .map(|ag| agent_display_name(ag))
            .collect();
        json!({
            "stage": w.stage,
            "active": w.is_running(),
            "awaitingUser": w.stage == "awaiting_user",
            "roundNum": w.round_num,
            "leadAgent": w.lead_agent,
            "waitingNames": waiting_names,
            "fixRound": w.fix_round,
            "maxFixRounds": w.max_fix_rounds,
        })
    });

    Ok(json!({
        "id": updated_room.id,
        "source": "room",
        "isRoom": true,
        "roomMode": updated_room.mode,
        "autoExecute": updated_room.auto_execute,
        "workflow": workflow_out,
        "queuedMessages": updated_room.queued_messages,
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

pub fn set_room_mode(
    room_id: &str,
    mode: Option<&str>,
    auto_execute: Option<bool>,
) -> Result<Value, String> {
    let mut guard = store().lock();
    let room = guard
        .iter_mut()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "Room not found".to_string())?;
    if let Some(m) = mode {
        room.mode = match m.trim() {
            "team" => "team".to_string(),
            _ => "parallel".to_string(),
        };
    }
    if let Some(ae) = auto_execute {
        room.auto_execute = ae;
        if let Some(ref mut wf) = room.workflow {
            wf.auto_execute = ae;
        }
    }
    ensure_single_lead(&mut room.participants);
    let out_mode = room.mode.clone();
    let out_auto = room.auto_execute;
    persist(&guard);
    Ok(json!({ "ok": true, "mode": out_mode, "autoExecute": out_auto }))
}

pub fn update_room_participants(
    room_id: &str,
    action: &str,
    agent: &str,
    model: Option<String>,
    effort: Option<String>,
    active: Option<bool>,
    role: Option<String>,
) -> Result<Value, String> {
    let mut guard = store().lock();
    let room = guard
        .iter_mut()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "Room not found".to_string())?;

    match action {
        "add" => {
            if !room.participants.iter().any(|p| p.agent == agent) {
                room.participants.push(RoomParticipant {
                    agent: agent.to_string(),
                    model: model.filter(|s| !s.trim().is_empty()),
                    effort: effort.filter(|s| !s.trim().is_empty()),
                    role: role.unwrap_or_else(|| "advisor".to_string()),
                    orca_session_id: None,
                    active: true,
                    working: false,
                    last_error: None,
                    synced_assistant_count: 0,
                    last_seen_room_msg_idx: 0,
                });
                ensure_single_lead(&mut room.participants);
            }
        }
        "remove" => {
            if room.participants.len() <= 1 {
                return Err("Room must keep at least one agent".to_string());
            }
            room.participants.retain(|p| p.agent != agent);
            ensure_single_lead(&mut room.participants);
        }
        "set_lead" => {
            if room.participants.iter().any(|p| p.agent == agent) {
                for p in &mut room.participants {
                    if p.agent == agent {
                        p.role = "lead".to_string();
                        p.active = true;
                    } else {
                        p.role = "advisor".to_string();
                    }
                }
            }
        }
        "update" => {
            if let Some(p) = room.participants.iter_mut().find(|x| x.agent == agent) {
                if let Some(a) = active {
                    if !(room.mode == "team" && p.role == "lead") {
                        p.active = a;
                    }
                }
                if model.is_some() {
                    p.model = model.filter(|s| !s.trim().is_empty());
                }
                if effort.is_some() {
                    p.effort = effort.filter(|s| !s.trim().is_empty());
                }
            }
            if let Some(ref r) = role {
                if r == "lead" && room.participants.iter().any(|p| p.agent == agent) {
                    for p in &mut room.participants {
                        p.role = if p.agent == agent {
                            "lead".to_string()
                        } else {
                            "advisor".to_string()
                        };
                    }
                }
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
        if let Some(ref mut wf) = room.workflow {
            if wf.is_running() {
                wf.stage = "cancelled".to_string();
                wf.waiting_agents.clear();
                push_stage_message(room, "cancelled", None, String::new());
            }
        }
        room.queued_messages.clear();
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
                let src_idx = if role == "assistant" {
                    let cur = assistant_cnt;
                    assistant_cnt += 1;
                    Some(cur)
                } else {
                    None
                };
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
                    stage: None,
                    source_idx: src_idx,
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
        role: "lead".to_string(),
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
            role: "advisor".to_string(),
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
        mode: "team".to_string(),
        auto_execute: false,
        created_at: now,
        updated_at: now,
        participants,
        messages,
        queued_messages: Vec::new(),
        workflow: None,
    };

    {
        let mut guard = store().lock();
        guard.insert(0, room);
        persist(&guard);
    }

    Ok(json!({ "ok": true, "id": room_id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_parser_handles_explicit_and_fallback_reviews() {
        assert!(!review_needs_changes("Everything looks clean.\nVERDICT: APPROVED"));
        assert!(review_needs_changes("Found a null deref in handler.\nVERDICT: CHANGES_NEEDED"));
        assert!(!review_needs_changes("Checked all files, no issues found."));
        assert!(review_needs_changes("There is a critical bug in auth check."));
    }

    #[test]
    fn single_lead_invariant_always_enforced() {
        let mut parts = vec![
            RoomParticipant {
                agent: "antigravity".into(),
                model: None,
                effort: None,
                role: "advisor".into(),
                orca_session_id: None,
                active: true,
                working: false,
                last_error: None,
                synced_assistant_count: 0,
                last_seen_room_msg_idx: 0,
            },
            RoomParticipant {
                agent: "codex".into(),
                model: None,
                effort: None,
                role: "advisor".into(),
                orca_session_id: None,
                active: true,
                working: false,
                last_error: None,
                synced_assistant_count: 0,
                last_seen_room_msg_idx: 0,
            },
        ];
        ensure_single_lead(&mut parts);
        assert_eq!(parts[0].role, "lead");
        assert_eq!(parts[1].role, "advisor");
    }

    #[test]
    fn streaming_messages_update_in_place_without_truncation_or_duplicates() {
        let mut room = Room {
            id: "room:test".into(),
            title: "Test".into(),
            workspace: "~".into(),
            workspace_path: ".".into(),
            mode: "team".into(),
            auto_execute: false,
            created_at: 1,
            updated_at: 1,
            participants: vec![RoomParticipant {
                agent: "codex".into(),
                model: None,
                effort: None,
                role: "lead".into(),
                orca_session_id: Some("sid-1".into()),
                active: true,
                working: true,
                last_error: None,
                synced_assistant_count: 0,
                last_seen_room_msg_idx: 0,
            }],
            messages: Vec::new(),
            queued_messages: Vec::new(),
            workflow: None,
        };

        // Poll 1: partial 1-letter stream while still working
        assert!(apply_live_assistant_messages(&mut room, "codex", &[("ر".into(), 10)], true));
        assert_eq!(room.messages.len(), 1);
        assert_eq!(room.messages[0].text, "ر");

        // Poll 2: complete finished reply updates the EXACT same message in place!
        assert!(apply_live_assistant_messages(
            &mut room,
            "codex",
            &[("رأيي إن كلود يبقى القائد وأنا المراجع.".into(), 12)],
            false
        ));
        assert_eq!(room.messages.len(), 1);
        assert_eq!(room.messages[0].text, "رأيي إن كلود يبقى القائد وأنا المراجع.");
        assert!(!room.participants[0].working);
    }
}
