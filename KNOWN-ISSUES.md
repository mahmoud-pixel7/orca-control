# Known issues (to fix in an upcoming update)

## 1. False "Failed" / "The message did not arrive. Send it again." while the agent is still working

**Status:** open, not fixed yet (recorded 2026-12-23).

**ملخص بالعربي:** البرنامج بيعلّم على المساعد إنه "فشل" وبيقول "الرسالة موصلتش، ابعتها تاني"، مع إن المساعد استلم الرسالة وكان لسه شغال في الخلفية، وفي الآخر سلّم الشغل كامل. والعلامة الحمرا بتفضل زي ما هي حتى بعد ما يسلّم.

### What happened (real case)

- Room: `room:749d59ab-69f8-4681-9030-98724b7d5439`, mode `parallel`, workspace `C:\Users\Mahmoud\Downloads\3d test\2`
  (task: rebuild the office photo in Blender, deliver MP4 tour + HTML viewer). Members: codex (lead), antigravity, claude, opencode2.
- Task sent 00:44:31 (local, 2026-12-23).
- 02:49:25 — Claude posted "the studio is ready, the video is still rendering (~50 min left)". It had started a long
  Blender render in the background and ended its turn.
- 02:49:25 (same second) — Orca Control added the stage row `agent_failed: MESSAGE_LOST` and set the participant to
  `turnState: failed`, `lastError: MESSAGE_LOST`. UI showed **Claude · Failed** chip and
  **"Claude: The message did not arrive. Send it again."**
- 02:49:29 → 03:36:30 — Claude kept working (woken by its background render), posted 5 more progress messages and
  delivered everything: `studio_tour.mp4` (written 03:35:25), `studio.html`, `studio.blend`.
- Final saved state still shows `turnState: failed`, `lastError: MESSAGE_LOST`, `lastSeenRoomMsgIdx: 0`.

No separate log file exists for Orca Control; evidence is in `%LOCALAPPDATA%\OrcaControl\rooms.json` (that room's
`participants` and `messages`).

### Likely cause (from the code, not yet confirmed by a test)

1. `src-tauri/src/rooms.rs` → `apply_turn`, branch `TurnPhase::Unknown`: if the chat is not `working` and more than
   `LOST_MESSAGE_MS` (45 s) passed since the turn started, the turn is settled as `Failed` with `MESSAGE_LOST`.
   When the agent ended its turn while a background job was running, the report for our message id came back
   `Unknown` (turn not matched to the sent message — see `turns.rs` `report_for_message` / `latest_report`), and the
   chat was momentarily not `working`, so it was judged lost even though a reply had just arrived.
2. `settle()` clears `pending_message_id`. After that, later replies from the same agent are still mirrored into the
   room, but nothing moves the participant out of `Failed` or removes the red stage row. So a member that recovers
   and finishes stays marked as failed forever.

### What the fix should do

- Do not declare `MESSAGE_LOST` when the agent has replied to this message (a reply row exists after the send), or
  while it is still producing output / has background work running.
- If a member marked `Failed`/`MESSAGE_LOST` posts new replies afterwards and its chat finishes cleanly, switch it
  back to `Done`, clear `lastError`, and remove or supersede the "did not arrive" stage row.
- Add a regression test reproducing: reply arrives → report `Unknown` + not working → must not fail; and
  failed → later replies + done → becomes `Done`.
