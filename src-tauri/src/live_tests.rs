//! Scenarios against a real, running Orca. They use the installed agents and a little of their
//! quota, so they only run when asked for:
//!
//! `ORCA_LIVE_WS=<empty folder> cargo test live_ -- --ignored --nocapture`

use crate::rooms::{self, Host, ParticipantSpec};
use crate::{orca_control, orca_rpc, sessions, turns};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

struct Log;

impl Host for Log {
    fn room_changed(&self, _: &str) {}
    fn notify(&self, _: &str, title: &str, _: &str, body: &str) {
        println!("  [notify] {title} — {body}");
    }
}

fn workspace() -> String {
    std::env::var("ORCA_LIVE_WS").expect("set ORCA_LIVE_WS to an empty test folder")
}

fn text(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn wait_for<F: FnMut() -> bool>(what: &str, secs: u64, mut done: F) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(secs), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(700));
    }
    println!("  {what}: {:.1}s", start.elapsed().as_secs_f32());
}

fn wait_chat(id: &str, secs: u64) -> Value {
    let sid = id.trim_start_matches("orca:").to_string();
    std::thread::sleep(Duration::from_millis(800));
    wait_for("chat idle", secs, || {
        orca_rpc::history_page(&sid, 50, 6_000).map_or(false, |p| {
            p["working"] == json!(false) && turns::latest_report(&p).phase.is_settled()
        })
    });
    sessions::build_orca_detail(&sid).unwrap()
}

fn last_reply(detail: &Value) -> String {
    let items = detail["items"].as_array().unwrap();
    let last = items.iter().rev().find(|i| i["role"] == json!("assistant"));
    last.map(|i| text(i, "text")).unwrap_or_default()
}

fn spec(agent: &str, role: &str) -> ParticipantSpec {
    ParticipantSpec {
        agent: agent.into(),
        model: None,
        effort: None,
        role: Some(role.into()),
    }
}

fn run_room(id: &str, secs: u64) -> Value {
    let mut detail = json!({});
    wait_for("room at rest", secs, || {
        rooms::step_room(id, &Log);
        detail = rooms::get_room_detail(id).unwrap();
        detail["working"] == json!(false)
    });
    for it in detail["items"].as_array().unwrap() {
        let who = if text(it, "type") == "stage" { text(it, "stage") } else { text(it, "role") };
        let body: String = text(it, "text").chars().take(110).collect();
        println!("  {who:<16} {:<12} {}", text(it, "agent"), body.replace('\n', " ⏎ "));
    }
    detail
}

#[test]
#[ignore]
fn live_agents_paths_and_models() {
    println!("healed: {:?}", orca_control::heal_agent_paths_live());
    let agents = orca_control::get_installed_agents(true);
    for a in agents["agents"].as_array().unwrap() {
        let id = text(a, "id");
        let m = sessions::get_agent_models(&id, true);
        let names: Vec<String> = m["models"].as_array().unwrap().iter().map(|x| text(x, "id")).collect();
        println!("{id}: {} models {:?} {}", names.len(), &names[..names.len().min(12)], m["error"]);
    }
}

#[test]
#[ignore]
fn live_antigravity_xhigh_launch() {
    let ws = workspace();
    let id_of = orca_rpc::new_operation_id;
    let chat = sessions::launch_orca_session(
        "antigravity",
        Some(&ws),
        "Reply with only: ok",
        None,
        Some("xhigh"),
        &id_of(),
    )
    .expect("Antigravity xhigh launch must succeed");
    assert_eq!(chat["warnings"], json!([]), "warnings: {}", chat["warnings"]);
    let id = text(&chat, "id");
    let sid = text(&chat, "sessionId");
    let detail = wait_chat(&id, 120);
    println!(
        "  antigravity xhigh -> model={:?}, effort={:?}, reply={:?}",
        detail["model"],
        detail["effort"],
        last_reply(&detail)
    );
    let (records, _) = sessions::load_orca_session_records();
    let cursor = records
        .get(&sid)
        .and_then(|r| r.get("providerHandleChain"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.last())
        .and_then(|link| link.pointer("/handle/resumeCursor"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    println!("  resumeCursor={cursor}");
    // Clean up test chat before assertions so the sidebar stays tidy even on failure
    let _ = orca_rpc::runtime_rpc("agentSession.delete", json!({ "sessionId": sid }), 8_000);
    assert_eq!(detail["effort"], json!("xhigh"), "expected xhigh effort in detail");
    assert!(
        cursor.contains("gemini-4-neon-xhigh"),
        "expected agy ACP resumeCursor to confirm gemini-4-neon-xhigh, got: {cursor}"
    );
}

#[test]
#[ignore]
fn live_single_chat_continue_and_switch() {
    let ws = workspace();
    let id_of = orca_rpc::new_operation_id;
    let start = Instant::now();
    let chat = sessions::launch_orca_session(
        "codex", Some(&ws), "Remember the number 41. Reply with only: ok", None, None, &id_of(),
    )
    .unwrap();
    println!("  launched in {:.1}s, warnings {}", start.elapsed().as_secs_f32(), chat["warnings"]);
    let id = text(&chat, "id");
    wait_chat(&id, 90);
    sessions::send_orca_message(&id, "Add one to it. Reply with only the number.", None, None, None, &id_of()).unwrap();
    let d = wait_chat(&id, 90);
    assert!(last_reply(&d).contains("42"), "{}", last_reply(&d));
    let sent = sessions::send_orca_message(
        &id, "Add one more to the last number. Reply with only the number.", Some("antigravity"), None, None, &id_of(),
    )
    .unwrap();
    println!("  switched from {}", sent["switchedFrom"]);
    let d = wait_chat(&id, 120);
    println!("  now {} says {}", text(&d, "agent"), last_reply(&d));
    assert!(last_reply(&d).contains("43"));
}

#[test]
#[ignore]
fn live_direct_room() {
    let made = rooms::create_room(
        vec![spec("codex", "lead"), spec("antigravity", "advisor")],
        Some(workspace()),
        "Reply with only the capital of Egypt in English.".into(),
        Some("parallel".into()),
        None,
    )
    .unwrap();
    let id = text(&made, "id");
    // Sent while both are busy: must reach the one named, and only it
    rooms::send_room_message(&id, "@antigravity reply with only the capital of France".into(), None).unwrap();
    let d = run_room(&id, 150);
    let said = |agent: &str| {
        let all = d["items"].as_array().unwrap();
        let own = all.iter().filter(|i| i["agent"] == json!(agent) && i["role"] == json!("assistant"));
        own.map(|i| text(i, "text")).collect::<Vec<_>>().join("\n")
    };
    // One reply or two: both questions are answered, and only by those they were for
    assert!(said("codex").contains("Cairo") && !said("codex").contains("Paris"));
    assert!(said("antigravity").contains("Cairo") && said("antigravity").contains("Paris"));
    rooms::delete_room(&id).unwrap();
}

#[test]
#[ignore]
fn live_team_room() {
    let ws = workspace();
    let made = rooms::create_room(
        vec![spec("codex", "lead"), spec("antigravity", "advisor")],
        Some(ws.clone()),
        "Create team.txt containing exactly the word done. Keep every reply under 25 words.".into(),
        Some("team".into()),
        Some(true),
    )
    .unwrap();
    let d = run_room(&text(&made, "id"), 420);
    println!("  final stage {}", d["workflow"]["stage"]);
    assert_eq!(d["workflow"]["stage"], json!("done"));
    assert_eq!(std::fs::read_to_string(format!("{ws}/team.txt")).unwrap().trim(), "done");
    rooms::delete_room(&text(&made, "id")).unwrap();
}

/// The whole way: plan, its review, a question about it, approval, work, review, and one of the ideas.
#[test]
#[ignore]
fn live_plan_review_and_ideas() {
    let ws = workspace();
    let made = rooms::create_room(
        vec![spec("codex", "lead"), spec("claude", "advisor")],
        Some(ws.clone()),
        "عايز صفحة واحدة split.html من غير مكتبات تقسم فاتورة المطعم على الأصحاب: كل واحد طلب إيه بكام، \
         والخدمة والضريبة بالنسبة، ويطلع كل واحد يدفع كام. حطوا خطة كويسة الأول. خلوا كل رد قصير."
            .into(),
        Some("team".into()),
        None,
    )
    .unwrap();
    let id = text(&made, "id");
    let stages = |d: &Value| -> Vec<String> {
        let all = d["items"].as_array().unwrap();
        all.iter().filter(|i| i["type"] == json!("stage")).map(|i| text(i, "stage")).collect()
    };
    let d = run_room(&id, 600);
    assert!(stages(&d).contains(&"plan_review".to_string()));
    assert_eq!((&d["workflow"]["stage"], &d["workflow"]["openPlan"]), (&json!("awaiting_user"), &json!(true)));

    rooms::send_room_message(&id, "سؤال بس: الفرق في التقريب هيتحسب على مين؟".into(), None).unwrap();
    println!("--- a question about the plan");
    let d = run_room(&id, 300);
    assert_eq!((&d["workflow"]["stage"], &d["workflow"]["openPlan"]), (&json!("awaiting_user"), &json!(true)));

    rooms::trigger_execute_lead(&id).unwrap();
    println!("--- approved");
    let d = run_room(&id, 1500);
    assert_eq!(d["workflow"]["stage"], json!("done"));
    assert!(std::path::Path::new(&ws).join("split.html").is_file());
    println!("{}", serde_json::to_string_pretty(&d["items"]).unwrap());

    let offers = d["items"].as_array().unwrap().iter().rev();
    let Some(offer) = offers.into_iter().find(|i| i["ideas"].as_array().map_or(false, |x| !x.is_empty())) else {
        println!("--- nobody had an idea");
        return;
    };
    println!("--- doing the first idea");
    rooms::do_ideas(&id, &text(offer, "id"), &[0]).unwrap();
    let d = run_room(&id, 1200);
    assert_eq!(d["workflow"]["stage"], json!("done"));
    rooms::delete_room(&id).unwrap();
}

/// "Go ahead" in the chat starts the waiting plan, without another round of planning.
#[test]
#[ignore]
fn live_plan_is_approved_in_words() {
    let ws = workspace();
    let made = rooms::create_room(
        vec![spec("codex", "lead"), spec("claude", "advisor")],
        Some(ws.clone()),
        "عايز ملف tips.md فيه 3 نصايح قصيرة لتنظيم الوقت. ده شغل محتاج خطة: اتفقوا الأول على النصايح. كل رد أقل من 40 كلمة."
            .into(),
        Some("team".into()),
        None,
    )
    .unwrap();
    let id = text(&made, "id");
    let d = run_room(&id, 400);
    assert_eq!((&d["workflow"]["stage"], &d["workflow"]["openPlan"]), (&json!("awaiting_user"), &json!(true)));
    assert_eq!((&d["chainEnabled"], &d["leaderChain"]), (&json!(true), &json!(["claude"])));
    rooms::send_room_message(&id, "تمام موافق، نفذوا".into(), None).unwrap();
    let d = run_room(&id, 600);
    let all = d["items"].as_array().unwrap();
    assert_eq!(all.iter().filter(|i| i["stage"] == json!("plan_review")).count(), 1, "planned once");
    assert_eq!(d["workflow"]["stage"], json!("done"));
    assert!(std::path::Path::new(&ws).join("tips.md").is_file());
    rooms::delete_room(&id).unwrap();
}

#[test]
#[ignore]
fn live_stop_during_launch_and_mid_turn() {
    let long = "Count from 1 to 400 slowly, writing one number per line with a short sentence about each.";
    let made = rooms::create_room(
        vec![spec("codex", "lead"), spec("antigravity", "advisor")],
        Some(workspace()),
        long.into(),
        Some("parallel".into()),
        None,
    )
    .unwrap();
    let id = text(&made, "id");
    std::thread::sleep(Duration::from_millis(400));
    let stopped = rooms::cancel_room(&id).unwrap();
    println!("  stop during launch: {stopped}");
    std::thread::sleep(Duration::from_secs(25));
    let d = rooms::get_room_detail(&id).unwrap();
    for p in d["participants"].as_array().unwrap() {
        let sid = text(p, "orcaSessionId");
        let busy = !sid.is_empty() && orca_rpc::history_page(&sid, 5, 6_000).unwrap()["working"] == json!(true);
        println!("  {} chat {sid} working={busy}", text(p, "agent"));
        assert!(!busy && p["working"] == json!(false));
    }

    rooms::send_room_message(&id, long.into(), None).unwrap();
    std::thread::sleep(Duration::from_secs(12));
    rooms::send_room_message(&id, "Also say hello.".into(), None).unwrap();
    let start = Instant::now();
    let stopped = rooms::cancel_room(&id).unwrap();
    println!("  stop mid-turn took {:.1}s: {stopped}", start.elapsed().as_secs_f32());
    assert_eq!(stopped["ok"], json!(true));
    rooms::send_room_message(&id, "Reply with only: back".into(), None).unwrap();
    let d = run_room(&id, 120);
    assert_eq!(d["state"], json!("done"));
    rooms::delete_room(&id).unwrap();
}

#[test]
#[ignore]
fn live_claude_starts_after_an_update() {
    println!("  healed: {:?}", orca_control::heal_agent_paths_live());
    let chat = sessions::launch_orca_session(
        "claude", Some(&workspace()), "Reply with only: ok", None, None, &orca_rpc::new_operation_id(),
    )
    .unwrap();
    let d = wait_chat(&text(&chat, "id"), 60);
    println!("  state {} model {} reply {:?}", d["state"], d["model"], last_reply(&d));
    for i in d["items"].as_array().unwrap().iter().filter(|i| i["type"] == json!("note")) {
        println!("  note {} {}", text(i, "tone"), text(i, "text"));
    }
}

/// A message sent to each member in the middle of its turn: when does the answer come, and does the
/// turn still end properly?
#[test]
#[ignore]
fn live_message_reaches_members_mid_turn() {
    let agents = std::env::var("ORCA_LIVE_AGENTS").unwrap_or("codex,claude,antigravity".into());
    let agents: Vec<&str> = agents.split(',').collect();
    let made = rooms::create_room(
        agents.iter().map(|a| spec(a, "advisor")).collect(),
        Some(workspace()),
        "Run the shell command `ping -n 25 127.0.0.1` in the foreground and wait for it to end. Then reply with only: finished".into(),
        Some("parallel".into()),
        None,
    )
    .unwrap();
    let id = text(&made, "id");
    wait_for("everyone at work", 90, || {
        rooms::step_room(&id, &Log);
        let d = rooms::get_room_detail(&id).unwrap();
        d["participants"].as_array().unwrap().iter().all(|p| p["turnState"] == json!("running"))
    });
    std::thread::sleep(Duration::from_secs(9));
    let start = Instant::now();
    rooms::send_room_message(&id, "@all Also: what is 6 times 7? Say the number.".into(), None).unwrap();
    println!("  handed over in {:.1}s", start.elapsed().as_secs_f32());
    let mut answered = std::collections::BTreeMap::new();
    wait_for("room at rest", 180, || {
        rooms::step_room(&id, &Log);
        let d = rooms::get_room_detail(&id).unwrap();
        for m in d["items"].as_array().unwrap() {
            if m["role"] == json!("assistant") && text(m, "text").contains("42") {
                answered.entry(text(m, "agent")).or_insert_with(|| start.elapsed().as_secs_f32());
            }
        }
        d["working"] == json!(false)
    });
    let d = run_room(&id, 5);
    println!("  answered after {answered:?}");
    for p in d["participants"].as_array().unwrap() {
        println!("  {} {} {}", text(p, "agent"), p["turnState"], p["lastError"]);
        assert_eq!(p["turnState"], json!("done"));
    }
    assert_eq!(answered.len(), agents.len());
    rooms::delete_room(&id).unwrap();
}

/// An agent that cannot read messages mid-turn: its work is not cut off, unless the user says so.
#[test]
#[ignore]
fn live_waiting_message_can_be_sent_now() {
    let id_of = orca_rpc::new_operation_id;
    let ping = "Run the shell command `ping -n 40 127.0.0.1` in the foreground and wait for it to end. Then reply with only: finished";
    let chat = sessions::launch_orca_session("opencode2", Some(&workspace()), ping, None, None, &id_of()).unwrap();
    let id = text(&chat, "id");
    std::thread::sleep(Duration::from_secs(12));
    sessions::send_orca_message(&id, "What is 6 times 7? Say only the number.", None, None, None, &id_of()).unwrap();
    std::thread::sleep(Duration::from_secs(4));
    let sid = id.trim_start_matches("orca:");
    let d = sessions::build_orca_detail(sid).unwrap();
    println!("  working {} waiting {}", d["working"], d["queuedMessages"]);
    assert_eq!(d["working"], json!(true));
    let waiting = text(&d["queuedMessages"][0], "id");
    let start = Instant::now();
    orca_rpc::send_queued_now(sid, &waiting).unwrap();
    let d = wait_chat(&id, 60);
    println!("  answered in {:.1}s: {} state {}", start.elapsed().as_secs_f32(), last_reply(&d), d["state"]);
    assert!(last_reply(&d).contains("42") && start.elapsed() < Duration::from_secs(20));
}

#[test]
#[ignore]
fn live_question_is_answered_once() {
    for mode in ["team", "equal"] {
        let made = rooms::create_room(
            vec![spec("codex", "lead"), spec("antigravity", "advisor")],
            Some(workspace()),
            "إيه عاصمة فرنسا؟ رد بكلمة واحدة.".into(),
            Some(mode.into()),
            Some(true),
        )
        .unwrap();
        let d = run_room(&text(&made, "id"), 150);
        println!("  {mode}: {}", d["workflow"]["stage"]);
        assert_eq!(d["workflow"]["stage"], json!("answered"));
        let replies = d["items"].as_array().unwrap().iter().filter(|i| i["role"] == json!("assistant")).count();
        assert_eq!(replies, 2);
        assert!(!d["items"].to_string().contains("NEXT:"));
        rooms::delete_room(&text(&made, "id")).unwrap();
    }
}

/// Each member picks a number; afterwards everyone must know whose number is whose, in every mode.
#[test]
#[ignore]
fn live_members_know_who_said_what() {
    let rooms: Vec<_> = ["team", "equal", "parallel"]
        .into_iter()
        .map(|mode| {
            let made = rooms::create_room(
                vec![spec("codex", "lead"), spec("claude", "advisor"), spec("antigravity", "advisor")],
                Some(workspace()),
                "A game, no files needed: each of you makes up a random four-digit number. Do not use any tool. Reply with only the number.".into(),
                Some(mode.into()),
                Some(false),
            )
            .unwrap();
            (mode, text(&made, "id"))
        })
        .collect();
    for (_, id) in &rooms {
        run_room(id, 150);
        rooms::send_room_message(
            id,
            "Who wrote which number, yourself included, and who sent the message that started the game? Reply on one line, exactly: Codex=<number>, Claude=<number>, Antigravity=<number>, starter=<name>".into(),
            None,
        )
        .unwrap();
    }
    for (mode, id) in &rooms {
        let d = run_room(id, 150);
        let said: Vec<(String, String)> = d["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["role"] == json!("assistant"))
            .map(|i| (text(i, "agent"), text(i, "text").trim().trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()))
            .collect();
        println!("  {mode}: {said:?}");
        for agent in ["codex", "claude", "antigravity"] {
            let number = &said.iter().find(|(a, _)| a == agent).unwrap().1;
            let answers: Vec<_> = said.iter().filter(|(_, s)| s.contains("starter")).collect();
            assert_eq!(answers.len(), 3);
            assert_eq!(said.iter().filter(|(_, s)| s == number).count(), 1, "two members picked the same number: run it again");
            assert!(answers.iter().all(|(_, s)| s.contains(&format!("{agent}={number}")) && s.contains("starter=user")));
        }
        rooms::delete_room(id).unwrap();
    }
}

#[test]
#[ignore]
fn live_equal_room() {
    let ws = workspace();
    let _ = std::process::Command::new("git").args(["-C", &ws, "init", "-q"]).status();
    let made = rooms::create_room(
        vec![spec("codex", "lead"), spec("claude", "advisor"), spec("antigravity", "advisor")],
        Some(ws.clone()),
        "Create equal.txt containing exactly the word done. Keep every reply under 40 words.".into(),
        Some("equal".into()),
        Some(true),
    )
    .unwrap();
    let d = run_room(&text(&made, "id"), 480);
    println!("  final stage {}", d["workflow"]["stage"]);
    assert_eq!(d["workflow"]["stage"], json!("done"));
    assert_eq!(std::fs::read_to_string(format!("{ws}/equal.txt")).unwrap().trim(), "done");
    rooms::delete_room(&text(&made, "id")).unwrap();
}

/// Closes Orca in the middle of a turn. Start it again by hand (or with the app) while this runs.
#[test]
#[ignore]
fn live_orca_closes_mid_turn() {
    let made = rooms::create_room(
        vec![spec("codex", "lead"), spec("antigravity", "advisor")],
        Some(workspace()),
        "Count from 1 to 400 slowly, writing one number per line with a short sentence about each.".into(),
        Some("team".into()),
        Some(true),
    )
    .unwrap();
    let id = text(&made, "id");
    std::thread::sleep(Duration::from_secs(12));
    orca_control::stop_orca().unwrap();
    println!("ORCA CLOSED");
    rooms::step_room(&id, &Log);
    let d = rooms::get_room_detail(&id).unwrap();
    println!("  while closed: offline={} state={}", d["offline"], d["state"]);
    assert_eq!(d["offline"], json!(true));
    wait_for("Orca is back", 90, || orca_rpc::runtime_rpc("agent.list", json!({}), 3_000).is_ok());
    let d = run_room(&id, 90);
    println!("  after restart: stage={} state={}", d["workflow"]["stage"], d["state"]);
    for p in d["participants"].as_array().unwrap() {
        println!("  {} {} {}", text(p, "agent"), p["turnState"], p["lastError"]);
    }
    rooms::send_room_message(&id, "Reply with only: back. Do nothing else.".into(), None).unwrap();
    rooms::set_room_mode(&id, None, Some(false)).unwrap();
    let d = run_room(&id, 120);
    assert_eq!(d["workflow"]["stage"], json!("awaiting_user"));
    rooms::delete_room(&id).unwrap();
}

/// Lets the real interface talk to the real backend: one JSON request per input line,
/// one `@@` answer per output line. Settings and rooms stay in the test folder.
#[test]
#[ignore]
fn live_ui() {
    use std::io::{BufRead, Write};
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_millis(1500));
        for r in sessions::get_all_sessions(false)["items"].as_array().into_iter().flatten() {
            if r["isRoom"] == json!(true) {
                rooms::step_room(&text(r, "id"), &Log);
            }
        }
    });
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        std::thread::spawn(move || {
            let req: Value = serde_json::from_str(&line).unwrap();
            let answer = match ui_command(&text(&req, "cmd"), &req["args"]) {
                Ok(v) => json!({ "id": req["id"], "ok": v }),
                Err(e) => json!({ "id": req["id"], "err": e }),
            };
            let mut out = std::io::stdout().lock();
            let _ = writeln!(out, "@@{answer}");
            let _ = out.flush();
        });
    }
}

fn ui_command(cmd: &str, a: &Value) -> Result<Value, String> {
    let s = |k: &str| text(a, k);
    let o = |k: &str| a[k].as_str().map(str::to_string);
    let force = a["force"].as_bool();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        match cmd {
            "get_home_path" => Ok(json!(workspace())),
            "get_app_state" => crate::get_app_state(force).await,
            "get_sessions" => crate::get_sessions(force).await,
            "get_session_detail" => crate::get_session_detail(s("id")).await,
            "get_agent_models" => crate::get_agent_models(s("agent"), force).await,
            // Tests never leave the test folder, whatever the interface asks for
            "launch_session" => crate::launch_session(s("agent"), Some(workspace()), s("prompt"), o("model"), o("effort"), None, None).await,
            "create_room" => {
                let members = serde_json::from_value(a["participants"].clone()).map_err(|e| e.to_string())?;
                crate::create_room(members, Some(workspace()), s("prompt"), o("mode"), a["autoExecute"].as_bool(), None, None).await
            }
            "send_message" => crate::send_message(s("id"), s("text"), o("agent"), o("model"), o("effort"), None, None).await,
            "send_room_message" => crate::send_room_message(s("roomId"), s("text"), None, None, None).await,
            "cancel_chat" => crate::cancel_chat(s("id")).await,
            "cancel_queued_message" => crate::cancel_queued_message(s("id"), s("msgId")).await,
            "room_discuss_round" => crate::room_discuss_round(s("roomId")).await,
            "room_execute_lead" => crate::room_execute_lead(s("roomId")).await,
            "room_review" => crate::room_review(s("roomId")).await,
            "room_do_ideas" => {
                let picks = serde_json::from_value(a["picks"].clone()).map_err(|e| e.to_string())?;
                crate::room_do_ideas(s("roomId"), s("messageId"), picks).await
            }
            "delete_room" => crate::delete_room(s("roomId")).await,
            "save_prefs" => Ok(a["next"].clone()),
            other => Err(format!("not in this test: {other}")),
        }
    })
}

/// Lists what the app would close as Orca's hidden browser, without closing it.
#[test]
#[ignore]
fn live_hidden_browser() {
    let all = crate::processes::orca_processes();
    println!("  orca processes {}, {} MB", all.len(), crate::processes::memory_mb(&all));
    println!("  hidden browser {:?}", crate::processes::hidden_browser());
}

/// Prints the chats as the side list gets them.
#[test]
#[ignore]
fn live_list() {
    let all = crate::sessions::get_all_sessions(true);
    let items = all["items"].as_array().cloned().unwrap_or_default();
    println!("  {} items", items.len());
    for it in items.iter().take(60) {
        println!("  {} | {} | {}", it["source"].as_str().unwrap_or(""), it["state"].as_str().unwrap_or(""), it["title"].as_str().unwrap_or("").chars().take(50).collect::<String>());
    }
}
