//! Persistent Multi-Agent Rooms with Team Workflow (Lead + Advisor/Reviewer) & Direct mode.
//!
//! - **Team mode (`mode == "team"`)**: One participant is the Lead (sole file writer), and the
//!   other active participants act as read-only Advisors & Reviewers. Each user task runs through
//!   an automatic, bounded pipeline:
//!   1. Plan (Lead, no file edits)
//!   2. Advise (Advisor(s), strictly read-only)
//!   3. Execute (Lead decides and implements)
//!   4. Review (Advisor(s), strictly read-only, structured verdict)
//!   5. Fix & Re-review (up to `max_fix_rounds` = 2 if concrete issues are found)
//! - **Direct mode (`mode == "parallel"`)**: Sends directly to whichever participants are toggled active.

use crate::limits::{agent_display_name, agent_monogram};
use crate::orca_rpc::{self, now_ms, truncate_clean};
use crate::paths;
use crate::prefs;
use crate::sessions;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tauri_plugin_notification::NotificationExt;
use uuid::Uuid;

const DEFAULT_MAX_FIX_ROUNDS: u32 = 2;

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
    "parallel".to_string()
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
    /// For `role == "stage"`: stage key ("planning" | "advising" | "executing" | "reviewing" | "fixing" | "approved" | "completed" | "cancelled")
    #[serde(default)]
    pub stage: Option<String>,
    pub text: String,
    pub at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamWorkflow {
    pub run_id: String,
    pub user_task: String,
    /// "planning" | "advising" | "executing" | "reviewing" | "fixing" | "done" | "cancelled"
    pub stage: String,
    pub lead_agent: String,
    pub advisor_agents: Vec<String>,
    #[serde(default)]
    pub advisor_idx: usize,
    #[serde(default)]
    pub fix_round: u32,
    #[serde(default = "default_max_fix")]
    pub max_fix_rounds: u32,
    #[serde(default)]
    pub plan_text: String,
    #[serde(default)]
    pub advisor_notes: Vec<(String, String)>,
    #[serde(default)]
    pub execution_summary: String,
    #[serde(default)]
    pub review_notes: Vec<(String, String)>,
    #[serde(default)]
    pub waiting_agent: Option<String>,
    #[serde(default)]
    pub waiting_baseline: usize,
    #[serde(default)]
    pub started_at: i64,
    #[serde(default)]
    pub step_started_at: i64,
}

fn default_max_fix() -> u32 {
    DEFAULT_MAX_FIX_ROUNDS
}

impl TeamWorkflow {
    pub fn is_active(&self) -> bool {
        matches!(
            self.stage.as_str(),
            "planning" | "advising" | "executing" | "reviewing" | "fixing"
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
    pub created_at: i64,
    pub updated_at: i64,
    pub participants: Vec<RoomParticipant>,
    pub messages: Vec<RoomMessage>,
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
/// Serializes Orca polling + message sync so `get_room_detail` and the background team watcher
/// never push duplicate replies for the same turn.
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
        }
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
            let wf_active = r.workflow.as_ref().map(|w| w.is_active()).unwrap_or(false);
            let working = wf_active || r.participants.iter().any(|p| p.working);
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
                "workflowStage": r.workflow.as_ref().filter(|w| w.is_active()).map(|w| w.stage.clone()),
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
    // Validate & auto-register workspace in Orca once upfront so participants never race or fail with selector_not_found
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
            last_seen_room_msg_idx: 1,
        });
    }
    ensure_single_lead(&mut room_parts);

    let room = Room {
        id: room_id.clone(),
        title: truncate_clean(&prompt_clean, 90),
        workspace: ws_label,
        workspace_path: ws_full.clone(),
        mode: room_mode.clone(),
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
            text: prompt_clean.clone(),
            at: now,
        }],
        workflow: None,
    };

    {
        let mut guard = store().lock();
        guard.insert(0, room);
        persist(&guard);
    }

    if room_mode == "team" {
        start_team_workflow(&room_id, &prompt_clean);
    } else {
        {
            let mut guard = store().lock();
            if let Some(r) = guard.iter_mut().find(|r| r.id == room_id) {
                for p in &mut r.participants {
                    if p.active {
                        p.working = true;
                    }
                }
                persist(&guard);
            }
        }
        dispatch_room_turn(&room_id, &prompt_clean, None);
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

    let (is_team_mode, effective_targets) = {
        let mut guard = store().lock();
        let room = guard
            .iter_mut()
            .find(|r| r.id == room_id)
            .ok_or_else(|| "Room not found".to_string())?;

        // Check explicit @mentions (if user specifically @mentions one agent, send directly to them!)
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
            text: text_clean.clone(),
            at: now,
        });
        room.updated_at = now;

        let use_team = room.mode == "team" && explicit.is_none();
        if !use_team {
            if let Some(ref mut wf) = room.workflow {
                if wf.is_active() {
                    wf.stage = "cancelled".to_string();
                    wf.waiting_agent = None;
                }
            }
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
        }
        persist(&guard);
        (use_team, explicit)
    };

    if is_team_mode {
        start_team_workflow(room_id, &text_clean);
    } else {
        dispatch_room_turn(room_id, &text_clean, effective_targets);
    }
    Ok(json!({ "ok": true, "id": room_id }))
}

// ---------------------------------------------------------------------------
// Team Mode Orchestration (Plan -> Advise -> Decide & Execute -> Review -> Fix)
// ---------------------------------------------------------------------------

fn build_plan_prompt(task: &str) -> String {
    format!(
        "[Team Mode — Stage 1: Plan Only (DO NOT EDIT FILES YET)]\n\
You are the Lead Engineer for this task. A specialist advisor will review your plan before you edit any files.\n\
1. Inspect what is needed and propose a concise, concrete plan (key changes, files, edge cases).\n\
2. Do NOT edit, create, or delete any project files yet — planning only.\n\n\
[User Request]\n{task}"
    )
}

fn build_advise_prompt(task: &str, lead_name: &str, plan: &str) -> String {
    format!(
        "[Team Mode — Stage 2: Advisor Review (STRICTLY READ-ONLY — DO NOT EDIT ANY FILES)]\n\
You are the Technical Advisor. The Lead ({lead_name}) proposed the plan below.\n\
1. Do NOT edit, create, or delete any files — you are strictly read-only.\n\
2. Briefly review the plan: flag concrete risks, missing edge cases, or simpler alternatives, or confirm it is solid.\n\
3. Keep your feedback focused and actionable.\n\n\
[User Request]\n{task}\n\n\
[Lead's Plan ({lead_name})]\n{}",
        truncate_clean(plan, 3200)
    )
}

fn build_execute_prompt(advisor_notes: &[(String, String)]) -> String {
    let notes_block = advisor_notes
        .iter()
        .map(|(a, txt)| format!("[{}]:\n{}", agent_display_name(a), truncate_clean(txt, 2200)))
        .collect::<Vec<_>>()
        .join("\n\n");
    format!(
        "[Team Mode — Stage 3: Decide & Execute]\n\
Review the advisor feedback below, make the final engineering decision, and implement the complete solution cleanly in the workspace.\n\
Verify your changes (tests/build where appropriate) and clearly summarize what you changed and verified.\n\n\
[Advisor Feedback]\n{notes_block}"
    )
}

fn build_review_prompt(task: &str, lead_name: &str, summary: &str, round: u32) -> String {
    let round_tag = if round == 0 {
        "Final Review".to_string()
    } else {
        format!("Re-review after Fixes (Round {round})")
    };
    format!(
        "[Team Mode — Stage 4: {round_tag} (STRICTLY READ-ONLY — DO NOT EDIT ANY FILES)]\n\
You are the Code Reviewer. The Lead ({lead_name}) completed implementation for the user request below.\n\
1. Inspect the actual changes in the workspace (do NOT modify any files yourself).\n\
2. Check for real bugs, regressions, edge cases, or missed requirements.\n\
3. End your reply on its own final line with EXACTLY one verdict:\n\
VERDICT: APPROVED\n\
or\n\
VERDICT: CHANGES_NEEDED\n\n\
[User Request]\n{task}\n\n\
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
        "[Team Mode — Stage 5: Fix Review Issues ({round}/{max_rounds})]\n\
Address the concrete issues raised by the reviewer(s) below, verify your fixes, and summarize what you fixed.\n\n\
[Reviewer Feedback]\n{notes_block}"
    )
}

pub fn review_needs_changes(text: &str) -> bool {
    // Check explicit VERDICT line first (scan from the bottom up so the final verdict wins)
    for line in text.lines().rev() {
        let up = line.trim().to_ascii_uppercase();
        if up.contains("VERDICT:") || up.starts_with("VERDICT ") {
            if up.contains("CHANGES_NEEDED") || up.contains("CHANGES NEEDED") || up.contains("REJECT") {
                return true;
            }
            if up.contains("APPROVED") || up.contains("PASS") || up.contains("LGTM") {
                return false;
            }
        }
    }
    let low = text.to_ascii_lowercase();
    if low.contains("verdict: approved") || low.contains("looks good to me") || low.contains("no issues found") {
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
        text,
        at: now,
    });
    room.updated_at = now;
}

/// Starts a fresh Team Mode workflow for `user_task` inside `room_id`.
fn start_team_workflow(room_id: &str, user_task: &str) {
    let setup = {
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

        if advisors.is_empty() {
            // No active advisors -> run lead directly without multi-stage overhead
            room.workflow = None;
            if let Some(p) = room.participants.iter_mut().find(|x| x.agent == lead.agent) {
                p.working = true;
                p.last_error = None;
            }
            persist(&guard);
            return dispatch_single_participant(room_id, &lead.agent, user_task, None);
        }

        let now = now_ms();
        let run_id = Uuid::new_v4().to_string();
        let baseline = lead.synced_assistant_count;
        room.workflow = Some(TeamWorkflow {
            run_id: run_id.clone(),
            user_task: user_task.to_string(),
            stage: "planning".to_string(),
            lead_agent: lead.agent.clone(),
            advisor_agents: advisors,
            advisor_idx: 0,
            fix_round: 0,
            max_fix_rounds: DEFAULT_MAX_FIX_ROUNDS,
            plan_text: String::new(),
            advisor_notes: Vec::new(),
            execution_summary: String::new(),
            review_notes: Vec::new(),
            waiting_agent: Some(lead.agent.clone()),
            waiting_baseline: baseline,
            started_at: now,
            step_started_at: now,
        });
        for p in &mut room.participants {
            p.working = p.agent == lead.agent;
            if p.working {
                p.last_error = None;
            }
        }
        push_stage_message(
            room,
            "planning",
            Some(&lead.agent),
            agent_display_name(&lead.agent),
        );
        persist(&guard);
        Some((lead.agent, run_id))
    };

    if let Some((lead_agent, run_id)) = setup {
        let prompt = build_plan_prompt(user_task);
        dispatch_single_participant(room_id, &lead_agent, &prompt, Some(run_id));
    }
}

/// Sends a single prompt to one specific participant in `room_id` on a background thread.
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
            room.messages.len(),
            p.model.clone(),
            p.effort.clone(),
            p.orca_session_id.clone(),
        )
    };

    let (ws, msg_len, model, effort, existing_sid) = info;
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
                part.last_seen_room_msg_idx = msg_len;
                match outcome {
                    Ok(Some(sid)) => {
                        part.orca_session_id = Some(sid);
                        part.last_error = None;
                    }
                    Ok(None) => {
                        part.working = false;
                        part.last_error = Some("No session ID returned".into());
                        if let Some(ref mut wf) = r.workflow {
                            if expected_run_id.as_deref() == Some(wf.run_id.as_str()) && wf.is_active() {
                                wf.stage = "cancelled".to_string();
                                wf.waiting_agent = None;
                            }
                        }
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
                            text: format!("{}: {e}", agent_display_name(&agent)),
                            at: now_ms(),
                        });
                        if let Some(ref mut wf) = r.workflow {
                            if expected_run_id.as_deref() == Some(wf.run_id.as_str()) && wf.is_active() {
                                wf.stage = "cancelled".to_string();
                                wf.waiting_agent = None;
                            }
                        }
                    }
                }
            }
            persist(&guard);
        }
    });
}

fn dispatch_room_turn(room_id: &str, user_text: &str, target_agents: Option<Vec<String>>) {
    let snapshot = {
        let guard = store().lock();
        guard.iter().find(|r| r.id == room_id).cloned()
    };
    let Some(room) = snapshot else {
        return;
    };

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

        dispatch_single_participant(room_id, &p.agent, &full_prompt, None);
    }
}

/// Synchronizes all participant Orca sessions for `room_id`, returning the latest Room snapshot
/// plus any pending approvals/questions across participants. Serialized via `SYNC_LOCK`.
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

            let assistant_msgs: Vec<&Value> = items
                .iter()
                .filter(|it| {
                    it.get("type").and_then(|v| v.as_str()) == Some("message")
                        && it.get("role").and_then(|v| v.as_str()) == Some("assistant")
                })
                .collect();

            if let Some(part) = room.participants.iter_mut().find(|x| x.agent == agent) {
                if part.working != working {
                    // Only clear working once Orca reports idle AND we received a reply or waited >12s
                    if working
                        || assistant_msgs.len() > part.synced_assistant_count
                        || (now_ms() - room.updated_at > 12_000)
                    {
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
                            stage: None,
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

    Ok((updated_room, pending_prompts))
}

/// Checks if an active Team Mode workflow step has completed and advances to the next stage!
fn step_team_workflow(room_id: &str, app: &AppHandle) {
    let Ok((synced, pending)) = sync_room_sessions(room_id) else {
        return;
    };
    if !pending.is_empty() {
        // An agent is waiting for user approval — hold cleanly until user responds
        return;
    }

    let Some(wf) = synced.workflow.clone() else {
        return;
    };
    if !wf.is_active() {
        return;
    }
    let Some(ref waiting_agent) = wf.waiting_agent else {
        return;
    };
    let Some(part) = synced.participants.iter().find(|p| &p.agent == waiting_agent) else {
        return;
    };

    // Still busy launching or generating
    if part.working || part.orca_session_id.is_none() {
        return;
    }
    // Wait until a new assistant message has actually arrived beyond the step's baseline
    if part.synced_assistant_count <= wf.waiting_baseline {
        // If >45s passed and the agent is idle with an error or no response, stop safely
        if now_ms() - wf.step_started_at > 45_000 {
            let mut guard = store().lock();
            if let Some(r) = guard.iter_mut().find(|r| r.id == room_id) {
                if let Some(ref mut w) = r.workflow {
                    if w.run_id == wf.run_id && w.is_active() {
                        w.stage = "cancelled".to_string();
                        w.waiting_agent = None;
                        persist(&guard);
                        let _ = app.emit("room-updated", json!({ "roomId": room_id }));
                    }
                }
            }
        }
        return;
    }

    // Gather all assistant replies from `waiting_agent` produced during this stage
    let last_stage_idx = synced
        .messages
        .iter()
        .rposition(|m| m.role == "stage")
        .map(|i| i + 1)
        .unwrap_or(0);
    let reply_parts: Vec<&str> = synced
        .messages
        .iter()
        .skip(last_stage_idx)
        .filter(|m| m.role == "assistant" && m.agent.as_deref() == Some(waiting_agent.as_str()))
        .map(|m| m.text.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let reply_text = if reply_parts.is_empty() {
        synced
            .messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && m.agent.as_deref() == Some(waiting_agent.as_str()))
            .map(|m| m.text.clone())
            .unwrap_or_default()
    } else {
        reply_parts.join("\n\n")
    };

    // Advance state machine under store lock and prepare next dispatch
    let mut next_dispatch: Option<(String, String, String)> = None; // (agent, prompt, run_id)
    let mut notify_done: Option<bool> = None; // Some(true) = approved, Some(false) = rounds cap

    {
        let mut guard = store().lock();
        let Some(room) = guard.iter_mut().find(|r| r.id == room_id) else {
            return;
        };
        let Some(ref mut w) = room.workflow else {
            return;
        };
        if w.run_id != wf.run_id || !w.is_active() {
            return;
        }

        let now = now_ms();
        let lead_agent = w.lead_agent.clone();
        let lead_name = agent_display_name(&lead_agent);
        let run_id = w.run_id.clone();

        match w.stage.as_str() {
            "planning" => {
                w.plan_text = reply_text;
                w.advisor_notes.clear();
                w.advisor_idx = 0;
                if let Some(adv) = w.advisor_agents.first().cloned() {
                    let baseline = room
                        .participants
                        .iter()
                        .find(|p| p.agent == adv)
                        .map(|p| p.synced_assistant_count)
                        .unwrap_or(0);
                    w.stage = "advising".to_string();
                    w.waiting_agent = Some(adv.clone());
                    w.waiting_baseline = baseline;
                    w.step_started_at = now;
                    let prompt = build_advise_prompt(&w.user_task, &lead_name, &w.plan_text);
                    if let Some(p) = room.participants.iter_mut().find(|p| p.agent == adv) {
                        p.working = true;
                        p.last_error = None;
                    }
                    push_stage_message(room, "advising", Some(&adv), agent_display_name(&adv));
                    next_dispatch = Some((adv, prompt, run_id));
                }
            }
            "advising" => {
                w.advisor_notes.push((waiting_agent.clone(), reply_text));
                w.advisor_idx += 1;
                if let Some(next_adv) = w.advisor_agents.get(w.advisor_idx).cloned() {
                    let baseline = room
                        .participants
                        .iter()
                        .find(|p| p.agent == next_adv)
                        .map(|p| p.synced_assistant_count)
                        .unwrap_or(0);
                    w.waiting_agent = Some(next_adv.clone());
                    w.waiting_baseline = baseline;
                    w.step_started_at = now;
                    let prompt = build_advise_prompt(&w.user_task, &lead_name, &w.plan_text);
                    if let Some(p) = room.participants.iter_mut().find(|p| p.agent == next_adv) {
                        p.working = true;
                        p.last_error = None;
                    }
                    push_stage_message(
                        room,
                        "advising",
                        Some(&next_adv),
                        agent_display_name(&next_adv),
                    );
                    next_dispatch = Some((next_adv, prompt, run_id));
                } else {
                    // All advisors responded -> Lead decides and executes!
                    let baseline = room
                        .participants
                        .iter()
                        .find(|p| p.agent == lead_agent)
                        .map(|p| p.synced_assistant_count)
                        .unwrap_or(0);
                    let prompt = build_execute_prompt(&w.advisor_notes);
                    w.stage = "executing".to_string();
                    w.waiting_agent = Some(lead_agent.clone());
                    w.waiting_baseline = baseline;
                    w.step_started_at = now;
                    if let Some(p) = room.participants.iter_mut().find(|p| p.agent == lead_agent) {
                        p.working = true;
                        p.last_error = None;
                    }
                    push_stage_message(room, "executing", Some(&lead_agent), lead_name.clone());
                    next_dispatch = Some((lead_agent, prompt, run_id));
                }
            }
            "executing" | "fixing" => {
                w.execution_summary = reply_text;
                w.review_notes.clear();
                w.advisor_idx = 0;
                if let Some(rev) = w.advisor_agents.first().cloned() {
                    let baseline = room
                        .participants
                        .iter()
                        .find(|p| p.agent == rev)
                        .map(|p| p.synced_assistant_count)
                        .unwrap_or(0);
                    let prompt = build_review_prompt(
                        &w.user_task,
                        &lead_name,
                        &w.execution_summary,
                        w.fix_round,
                    );
                    w.stage = "reviewing".to_string();
                    w.waiting_agent = Some(rev.clone());
                    w.waiting_baseline = baseline;
                    w.step_started_at = now;
                    if let Some(p) = room.participants.iter_mut().find(|p| p.agent == rev) {
                        p.working = true;
                        p.last_error = None;
                    }
                    push_stage_message(room, "reviewing", Some(&rev), agent_display_name(&rev));
                    next_dispatch = Some((rev, prompt, run_id));
                } else {
                    w.stage = "done".to_string();
                    w.waiting_agent = None;
                    push_stage_message(room, "completed", None, String::new());
                    notify_done = Some(true);
                }
            }
            "reviewing" => {
                w.review_notes.push((waiting_agent.clone(), reply_text));
                w.advisor_idx += 1;
                if let Some(next_rev) = w.advisor_agents.get(w.advisor_idx).cloned() {
                    let baseline = room
                        .participants
                        .iter()
                        .find(|p| p.agent == next_rev)
                        .map(|p| p.synced_assistant_count)
                        .unwrap_or(0);
                    let prompt = build_review_prompt(
                        &w.user_task,
                        &lead_name,
                        &w.execution_summary,
                        w.fix_round,
                    );
                    w.waiting_agent = Some(next_rev.clone());
                    w.waiting_baseline = baseline;
                    w.step_started_at = now;
                    if let Some(p) = room.participants.iter_mut().find(|p| p.agent == next_rev) {
                        p.working = true;
                        p.last_error = None;
                    }
                    push_stage_message(
                        room,
                        "reviewing",
                        Some(&next_rev),
                        agent_display_name(&next_rev),
                    );
                    next_dispatch = Some((next_rev, prompt, run_id));
                } else {
                    let needs_fix = w
                        .review_notes
                        .iter()
                        .any(|(_, txt)| review_needs_changes(txt));
                    if !needs_fix {
                        w.stage = "done".to_string();
                        w.waiting_agent = None;
                        push_stage_message(room, "approved", None, String::new());
                        notify_done = Some(true);
                    } else if w.fix_round < w.max_fix_rounds {
                        w.fix_round += 1;
                        let baseline = room
                            .participants
                            .iter()
                            .find(|p| p.agent == lead_agent)
                            .map(|p| p.synced_assistant_count)
                            .unwrap_or(0);
                        let prompt =
                            build_fix_prompt(&w.review_notes, w.fix_round, w.max_fix_rounds);
                        let round_lbl = format!("{lead_name} ({}/{})", w.fix_round, w.max_fix_rounds);
                        w.stage = "fixing".to_string();
                        w.waiting_agent = Some(lead_agent.clone());
                        w.waiting_baseline = baseline;
                        w.step_started_at = now;
                        if let Some(p) = room.participants.iter_mut().find(|p| p.agent == lead_agent)
                        {
                            p.working = true;
                            p.last_error = None;
                        }
                        push_stage_message(room, "fixing", Some(&lead_agent), round_lbl);
                        next_dispatch = Some((lead_agent, prompt, run_id));
                    } else {
                        w.stage = "done".to_string();
                        w.waiting_agent = None;
                        push_stage_message(room, "completed", None, String::new());
                        notify_done = Some(false);
                    }
                }
            }
            _ => {}
        }

        persist(&guard);
    }

    let _ = app.emit("room-updated", json!({ "roomId": room_id }));

    if let Some((target_agent, prompt, run_id)) = next_dispatch {
        dispatch_single_participant(room_id, &target_agent, &prompt, Some(run_id));
    }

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

/// Lightweight background driver advancing active Team Mode workflows even when minimized to tray.
pub fn spawn_team_watcher(app: AppHandle) {
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(2));
        let active_room_ids: Vec<String> = {
            let guard = store().lock();
            guard
                .iter()
                .filter(|r| r.workflow.as_ref().map(|w| w.is_active()).unwrap_or(false))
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
            step_team_workflow(&rid, &app);
        }
    });
}

/// Polls each participant's live Orca session, pulls any new assistant replies into the unified room timeline,
/// and surfaces pending approvals from any participant.
pub fn get_room_detail(room_id: &str) -> Result<Value, String> {
    let (updated_room, pending_prompts) = sync_room_sessions(room_id)?;

    let wf_active = updated_room
        .workflow
        .as_ref()
        .map(|w| w.is_active())
        .unwrap_or(false);
    let working_any = wf_active || updated_room.participants.iter().any(|p| p.working);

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
        json!({
            "stage": w.stage,
            "active": w.is_active(),
            "leadAgent": w.lead_agent,
            "waitingAgent": w.waiting_agent,
            "waitingAgentName": w.waiting_agent.as_deref().map(agent_display_name),
            "fixRound": w.fix_round,
            "maxFixRounds": w.max_fix_rounds,
        })
    });

    Ok(json!({
        "id": updated_room.id,
        "source": "room",
        "isRoom": true,
        "roomMode": updated_room.mode,
        "workflow": workflow_out,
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

pub fn set_room_mode(room_id: &str, mode: &str) -> Result<Value, String> {
    let clean = match mode.trim() {
        "team" => "team",
        _ => "parallel",
    };
    let mut guard = store().lock();
    let room = guard
        .iter_mut()
        .find(|r| r.id == room_id)
        .ok_or_else(|| "Room not found".to_string())?;
    room.mode = clean.to_string();
    ensure_single_lead(&mut room.participants);
    persist(&guard);
    Ok(json!({ "ok": true, "mode": clean }))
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
                    // In team mode, lead always remains active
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
            if wf.is_active() {
                wf.stage = "cancelled".to_string();
                wf.waiting_agent = None;
                push_stage_message(room, "cancelled", None, String::new());
            }
        }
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

/// Promotes an existing live single-agent Orca session into a Multi-Agent Room (defaulting to Team mode
/// with the original agent as Lead and the newly added agent as Advisor/Reviewer).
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
                    stage: None,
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
        created_at: now,
        updated_at: now,
        participants,
        messages,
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
}
