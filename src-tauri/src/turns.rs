//! Reads the real state of one agent turn out of an Orca history page.
//!
//! Every message we send carries an ID we choose. Orca stamps that ID on the user item
//! (`orca:<id>`), on the submission row, and on the turn it opens (`turn.userItemId`). Following the
//! ID is exact: it tells "still running", "finished", "failed", "stopped by the user" and "stopped on
//! a usage limit" apart without counting messages or guessing from silence.

use crate::auto_continue;
use crate::orca_rpc::now_ms;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnPhase {
    /// The page holds no trace of the message (yet)
    Unknown,
    /// Accepted by Orca, waiting to be handed to the agent
    Pending,
    /// Waiting behind another turn in the same chat
    Queued,
    Running,
    Done,
    Failed,
    /// Stopped by a person, or cut off when Orca closed
    Cancelled,
}

impl TurnPhase {
    pub fn is_settled(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LimitStop {
    pub resets_at: Option<i64>,
}

#[derive(Debug, Clone)]
pub struct TurnReport {
    pub phase: TurnPhase,
    pub turn_item_id: Option<String>,
    pub limit: Option<LimitStop>,
    pub error: Option<String>,
}

impl TurnReport {
    fn of(phase: TurnPhase) -> Self {
        Self { phase, turn_item_id: None, limit: None, error: None }
    }
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(v, |cur, key| cur.get(*key)).and_then(|x| x.as_str())
}

/// Orca nests the lifecycle under `latestTurn.turn`; the flat form is accepted for older versions.
pub fn latest_turn(page: &Value) -> Option<&Value> {
    let latest = page.get("latestTurn").filter(|v| v.is_object())?;
    Some(latest.get("turn").filter(|v| v.is_object()).unwrap_or(latest))
}

fn phase_of(turn: &Value) -> TurnPhase {
    let state = str_at(turn, &["state"]).unwrap_or("");
    let outcome = str_at(turn, &["outcome"]).unwrap_or("");
    match (state, outcome) {
        ("running", _) => TurnPhase::Running,
        (_, "failure") | ("failed", _) | ("error", _) => TurnPhase::Failed,
        ("interrupted", _) | (_, "cancellation" | "interruption" | "superseded" | "unconfirmed") => {
            TurnPhase::Cancelled
        }
        ("completed", _) => TurnPhase::Done,
        _ => TurnPhase::Unknown,
    }
}

fn items(page: &Value) -> &[Value] {
    page.get("items").and_then(|v| v.as_array()).map(|v| v.as_slice()).unwrap_or(&[])
}

/// The last failure row that belongs to this turn: `(text, usage limit)`.
fn failure_row(page: &Value, turn_item_id: Option<&str>) -> (Option<String>, Option<LimitStop>) {
    for it in items(page).iter().rev() {
        let body = it.get("body").unwrap_or(&Value::Null);
        let kind = str_at(body, &["kind"]).unwrap_or("");
        if let (Some(want), Some(have)) = (turn_item_id, str_at(it, &["turnScope", "turnItemId"])) {
            if want != have {
                continue;
            }
        }
        if kind == "message" && str_at(body, &["role"]) == Some("user") {
            break;
        }
        let failure_kind = str_at(body, &["failure", "kind"]).unwrap_or("");
        let is_error = kind == "error" || str_at(body, &["tone"]) == Some("error");
        if failure_kind == "cancelUnconfirmed" || (failure_kind.is_empty() && !is_error) {
            continue;
        }
        let text = str_at(body, &["text"])
            .or_else(|| str_at(body, &["message"]))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let limit = if failure_kind == "usageLimitReached" {
            Some(LimitStop {
                resets_at: body
                    .pointer("/failure/usageLimit/resetsAt")
                    .and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64))),
            })
        } else {
            text.as_deref().and_then(limit_from_text)
        };
        return (text, limit);
    }
    (None, None)
}

fn limit_from_text(text: &str) -> Option<LimitStop> {
    auto_continue::text_indicates_rate_limit(text).then(|| LimitStop {
        resets_at: auto_continue::parse_retry_delay_ms(text).map(|d| now_ms() + d),
    })
}

/// Assistant text of one turn, used only to explain a turn Orca already marked as failed.
fn turn_text(page: &Value, turn_item_id: Option<&str>) -> String {
    items(page)
        .iter()
        .filter(|it| {
            str_at(it, &["body", "kind"]) == Some("message")
                && str_at(it, &["body", "role"]) == Some("assistant")
                && turn_item_id.map_or(true, |id| str_at(it, &["turnScope", "turnItemId"]) == Some(id))
        })
        .filter_map(|it| it.pointer("/body/blocks").and_then(|v| v.as_array()))
        .flatten()
        .filter_map(|b| str_at(b, &["text"]))
        .collect::<Vec<_>>()
        .join("\n")
}

fn settle(page: &Value, turn: &Value, turn_item_id: Option<String>) -> TurnReport {
    let mut report = TurnReport::of(phase_of(turn));
    report.turn_item_id = turn_item_id;
    if report.phase == TurnPhase::Failed {
        let (text, limit) = failure_row(page, report.turn_item_id.as_deref());
        report.limit = limit.or_else(|| {
            let said = turn_text(page, report.turn_item_id.as_deref());
            (said.len() < 600).then(|| limit_from_text(&said)).flatten()
        });
        report.error = text;
    }
    report
}

/// State of the newest turn in the chat, whoever started it.
pub fn latest_report(page: &Value) -> TurnReport {
    let working = page.get("working").and_then(|v| v.as_bool()).unwrap_or(false);
    let Some(turn) = latest_turn(page) else {
        // A chat whose agent never started has no turn at all, only a rejected submission
        let last_id = page
            .get("submissions")
            .and_then(|v| v.as_array())
            .and_then(|a| a.last())
            .and_then(|s| str_at(s, &["clientMessageId"]));
        return match last_id {
            Some(id) => submission_report(page, id),
            None => TurnReport::of(if working { TurnPhase::Running } else { TurnPhase::Unknown }),
        };
    };
    let id = str_at(page, &["latestTurn", "itemId"]).map(str::to_string);
    let mut report = settle(page, turn, id);
    if working && report.phase == TurnPhase::Done {
        report.phase = TurnPhase::Running;
    }
    report
}

fn submission_report(page: &Value, message_id: &str) -> TurnReport {
    let queued = page
        .get("queuedMessages")
        .and_then(|v| v.as_array())
        .and_then(|a| a.iter().find(|q| str_at(q, &["messageId"]) == Some(message_id)));
    if let Some(q) = queued {
        if str_at(q, &["state"]) != Some("returned") {
            return TurnReport::of(TurnPhase::Queued);
        }
    }
    let submission = page
        .get("submissions")
        .and_then(|v| v.as_array())
        .and_then(|a| a.iter().rev().find(|s| str_at(s, &["clientMessageId"]) == Some(message_id)));
    let rejected = submission.map_or(false, |s| str_at(s, &["dispatchState"]) == Some("rejected"));
    if rejected || queued.is_some() {
        let error = submission
            .and_then(|s| str_at(s, &["reason"]))
            .or_else(|| queued.and_then(|q| str_at(q, &["returnedReason"])))
            .map(str::to_string);
        let limited = submission.map_or(false, |s| str_at(s, &["rejection", "kind"]) == Some("usageLimitReached"));
        let limit = error
            .as_deref()
            .and_then(limit_from_text)
            .or_else(|| limited.then_some(LimitStop { resets_at: None }));
        return TurnReport { phase: TurnPhase::Failed, turn_item_id: None, limit, error };
    }
    match submission {
        // Orca lost track of the hand-over (it was closed mid-send); the turn will never report back
        Some(s)
            if str_at(s, &["dispatchState"]) == Some("unknown")
                && s.get("recovered").and_then(|v| v.as_bool()) == Some(true) =>
        {
            TurnReport::of(TurnPhase::Cancelled)
        }
        Some(_) => TurnReport::of(TurnPhase::Pending),
        None => TurnReport::of(TurnPhase::Unknown),
    }
}

/// State of the turn opened by the message we sent with `message_id`.
pub fn report_for_message(page: &Value, message_id: &str) -> TurnReport {
    let working = page.get("working").and_then(|v| v.as_bool()).unwrap_or(false);
    // A queued message can be re-keyed when its turn comes; follow it to the new ID
    let sent_as = page
        .get("submissions")
        .and_then(|v| v.as_array())
        .and_then(|a| a.iter().rev().find(|s| str_at(s, &["queuedMessageId"]) == Some(message_id)))
        .and_then(|s| str_at(s, &["clientMessageId"]))
        .unwrap_or(message_id);
    let submission = page
        .get("submissions")
        .and_then(|v| v.as_array())
        .and_then(|a| a.iter().rev().find(|s| str_at(s, &["clientMessageId"]) == Some(sent_as)));
    // Most turns name our message; Claude's name the ID Claude itself gave it
    let user_item = format!("orca:{sent_as}");
    let provider_item = submission.and_then(|s| str_at(s, &["providerItemId"]));
    let is_ours = |turn: &Value| {
        str_at(turn, &["userItemId"]).map_or(false, |id| id == user_item || Some(id) == provider_item)
    };
    // Should an agent name it in yet another way: a turn asked for after our message was handed over
    let sent_at = submission
        .filter(|s| str_at(s, &["dispatchState"]) == Some("accepted"))
        .and_then(|s| s.get("submittedAt"))
        .and_then(|v| v.as_i64());
    let is_after_ours = |turn: &Value| {
        let asked = turn.get("requestedAt").or_else(|| turn.get("startedAt")).and_then(|v| v.as_i64());
        matches!((asked, sent_at), (Some(asked), Some(sent)) if asked >= sent)
    };

    let latest_id = str_at(page, &["latestTurn", "itemId"]);
    let latest = latest_turn(page);
    let own = latest
        .filter(|t| is_ours(t))
        .map(|t| (t, latest_id))
        .or_else(|| {
            items(page).iter().rev().find_map(|it| {
                let body = it.get("body")?;
                (str_at(body, &["kind"]) == Some("turn") && is_ours(body))
                    .then(|| (body, str_at(it, &["itemId"])))
            })
        })
        .or_else(|| latest.filter(|t| is_after_ours(t)).map(|t| (t, latest_id)));

    let Some((turn, turn_id)) = own else {
        return submission_report(page, sent_as);
    };
    // Cut off by a newer message on purpose: the work goes on in the turn that answers that one
    if turn.get("steered").and_then(|v| v.as_bool()) == Some(true) && str_at(turn, &["outcome"]) == Some("cancellation") {
        return latest_report(page);
    }
    let mut report = settle(page, turn, turn_id.map(str::to_string));
    // An agent can finish its reply, then keep going when its background task returns
    if working && report.phase.is_settled() {
        report.phase = TurnPhase::Running;
    } else if report.phase == TurnPhase::Done {
        if let Some(later) = latest.filter(|t| t.get("userItemId").map_or(true, |v| v.is_null())) {
            let later_report = settle(page, later, latest_id.map(str::to_string));
            if later_report.phase.is_settled() {
                return later_report;
            }
        }
    }
    report
}

/// Whether a message that joined a running turn is still waiting for its answer. Agents that take
/// messages mid-turn answer it inside that turn; the others get it right after.
pub fn still_to_answer(page: &Value, message_id: &str, recent: bool) -> bool {
    if page.get("working").and_then(|v| v.as_bool()).unwrap_or(false) {
        return true;
    }
    let rows = |key: &str| page.get(key).and_then(|v| v.as_array()).map(|v| v.as_slice()).unwrap_or(&[]);
    let queued = rows("queuedMessages")
        .iter()
        .any(|q| str_at(q, &["messageId"]) == Some(message_id) && str_at(q, &["state"]) != Some("returned"));
    let submission = rows("submissions").iter().rev().find(|s| {
        str_at(s, &["clientMessageId"]) == Some(message_id) || str_at(s, &["queuedMessageId"]) == Some(message_id)
    });
    match submission.and_then(|s| str_at(s, &["dispatchState"])) {
        Some("accepted" | "rejected") => false,
        // Not handed over yet. An idle chat that stays like this has lost it
        _ => queued || recent,
    }
}

/// Exact usage-limit stop of the newest turn: `(turn item ID, reset time)`, needed to call off
/// Orca's own automatic continue.
pub fn limit_cut(page: &Value) -> Option<(String, i64)> {
    let report = latest_report(page);
    let resets_at = report.limit?.resets_at?;
    Some((report.turn_item_id?, resets_at))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn page(state: &str, outcome: Option<&str>, extra_items: Vec<Value>) -> Value {
        let mut turn = json!({ "turnId": "t1", "state": state, "userItemId": "orca:m1" });
        if let Some(o) = outcome {
            turn["outcome"] = json!(o);
        }
        let mut list = vec![json!({
            "itemId": "orca:m1", "observedAt": 100,
            "body": { "kind": "message", "role": "user", "blocks": [{ "type": "text", "text": "do it" }] },
            "turnScope": { "kind": "thread" }
        })];
        list.extend(extra_items);
        json!({
            "working": state == "running",
            "latestTurn": { "itemId": "turn-1", "observedAt": 101, "turn": turn },
            "submissions": [{ "clientMessageId": "m1", "dispatchState": "accepted" }],
            "queuedMessages": [], "items": list
        })
    }

    pub fn assistant(id: &str, text: &str) -> Value {
        json!({
            "itemId": id, "observedAt": 110,
            "body": { "kind": "message", "role": "assistant", "blocks": [{ "type": "text", "text": text }] },
            "turnScope": { "kind": "turn", "turnItemId": "turn-1" }
        })
    }

    fn status(failure: Value, tone: &str, text: &str) -> Value {
        json!({
            "itemId": "s1", "observedAt": 120,
            "body": { "kind": "status", "tone": tone, "text": text, "failure": failure },
            "turnScope": { "kind": "turn", "turnItemId": "turn-1" }
        })
    }

    #[test]
    fn follows_a_turn_from_running_to_done() {
        assert_eq!(report_for_message(&page("running", None, vec![]), "m1").phase, TurnPhase::Running);
        assert_eq!(report_for_message(&page("completed", Some("success"), vec![]), "m1").phase, TurnPhase::Done);
        assert_eq!(report_for_message(&page("completed", Some("success"), vec![]), "other").phase, TurnPhase::Unknown);
    }

    /// Shape taken from a live Claude chat: the turn names Claude's own ID, not ours.
    #[test]
    fn claude_turns_are_found_by_the_id_claude_gave() {
        let mut p = page("completed", Some("success"), vec![]);
        p["latestTurn"]["turn"]["userItemId"] = json!("claude:s:u1");
        assert_eq!(report_for_message(&p, "m1").phase, TurnPhase::Pending);
        p["submissions"][0]["providerItemId"] = json!("claude:s:u1");
        assert_eq!(report_for_message(&p, "m1").phase, TurnPhase::Done);
    }

    #[test]
    fn a_turn_named_in_an_unknown_way_is_ours_when_it_came_after_our_message() {
        let mut p = page("completed", Some("success"), vec![]);
        p["latestTurn"]["turn"]["userItemId"] = json!("new-format");
        p["latestTurn"]["turn"]["requestedAt"] = json!(500);
        p["submissions"][0]["submittedAt"] = json!(600);
        assert_eq!(report_for_message(&p, "m1").phase, TurnPhase::Pending);
        p["submissions"][0]["submittedAt"] = json!(400);
        assert_eq!(report_for_message(&p, "m1").phase, TurnPhase::Done);
    }

    #[test]
    fn stop_is_a_cancel_even_when_the_agent_cannot_confirm_it() {
        let p = page("interrupted", Some("cancellation"), vec![status(
            json!({ "kind": "cancelUnconfirmed" }), "warning", "Codex could not confirm Stop.")]);
        let r = report_for_message(&p, "m1");
        assert_eq!(r.phase, TurnPhase::Cancelled);
        assert!(r.limit.is_none() && r.error.is_none());
    }

    #[test]
    fn usage_limit_gives_the_exact_reset_time() {
        let p = page("completed", Some("failure"), vec![status(
            json!({ "kind": "usageLimitReached", "usageLimit": { "resetsAt": 9_000_000 } }),
            "warning", "Claude hit its usage limit.")]);
        assert_eq!(report_for_message(&p, "m1").limit, Some(LimitStop { resets_at: Some(9_000_000) }));
        assert_eq!(limit_cut(&p), Some(("turn-1".into(), 9_000_000)));
    }

    #[test]
    fn a_good_reply_about_rate_limits_is_not_a_limit_stop() {
        let p = page("completed", Some("success"), vec![assistant("a1", "Added a rate limit of 5 requests per minute.")]);
        let r = report_for_message(&p, "m1");
        assert_eq!(r.phase, TurnPhase::Done);
        assert!(r.limit.is_none());
    }

    #[test]
    fn agent_that_never_started_is_a_failure_with_a_reason() {
        let p = json!({
            "working": false, "latestTurn": null, "items": [],
            "submissions": [{ "clientMessageId": "m1", "dispatchState": "rejected",
                "reason": "Claude's Command didn't start Claude", "rejection": { "kind": "agentCommandNotRunnable" } }],
            "queuedMessages": [{ "messageId": "m1", "state": "returned" }]
        });
        let r = report_for_message(&p, "m1");
        assert_eq!(r.phase, TurnPhase::Failed);
        assert!(r.error.unwrap().contains("didn't start"));
        assert!(r.limit.is_none());
        assert_eq!(latest_report(&p).phase, TurnPhase::Failed);
    }

    #[test]
    fn a_joined_message_keeps_the_turn_open_until_it_is_answered() {
        let mut p = page("running", None, vec![]);
        assert!(still_to_answer(&p, "m2", false), "the turn it joined is still going");
        p["working"] = json!(false);
        assert!(still_to_answer(&p, "m2", true), "just sent, not on the page yet");
        assert!(!still_to_answer(&p, "m2", false), "lost: must not hold the room forever");
        p["queuedMessages"] = json!([{ "messageId": "m2", "state": "waiting" }]);
        assert!(still_to_answer(&p, "m2", false));
        p["queuedMessages"] = json!([]);
        p["submissions"].as_array_mut().unwrap().push(json!({ "clientMessageId": "m2", "dispatchState": "accepted" }));
        assert!(!still_to_answer(&p, "m2", true));
    }

    #[test]
    fn a_turn_replaced_by_a_newer_message_is_not_a_stop() {
        let mut p = page("completed", Some("success"), vec![]);
        p["latestTurn"]["turn"]["userItemId"] = json!("orca:m2");
        p["items"].as_array_mut().unwrap().push(json!({
            "itemId": "turn-0", "observedAt": 100,
            "body": { "kind": "turn", "turnId": "t0", "state": "interrupted", "outcome": "cancellation",
                "steered": true, "userItemId": "orca:m1" }
        }));
        assert_eq!(report_for_message(&p, "m1").phase, TurnPhase::Done);
        p["items"][1]["body"]["steered"] = json!(false);
        assert_eq!(report_for_message(&p, "m1").phase, TurnPhase::Cancelled);
    }

    #[test]
    fn waiting_message_is_queued() {
        let mut p = page("running", None, vec![]);
        p["queuedMessages"] = json!([{ "messageId": "m2", "state": "waiting" }]);
        assert_eq!(report_for_message(&p, "m2").phase, TurnPhase::Queued);
    }
}
