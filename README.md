# Orca Control · أوركا — مركز التحكم

A minimal, native Windows desktop control center for **Orca** AI agents — built with a **Rust + Tauri v2** core and a single-screen bilingual (**Arabic RTL / English LTR**) interface in **Dark** and **Light** themes.

مركز تحكم محلي وخفيف لوكلاء الذكاء الاصطناعي عبر **أوركا** — مبني بقلب **Rust** في نافذة ويندوز مستقلة (شاشة واحدة موحّدة تدعم العربي والإنجليزي، والوضع الفاتح والغامق، مع أيقونة في شريط المهام).

---

## Key Features · أهم المميزات

- **Single Unified Screen:** Conversations grouped by what needs you first, how much of each provider's 5-hour and weekly limit is used, side by side (0 to 100%, blue then yellow then red) and when each starts over, and the chat itself. Chats at work carry a spinner, and the agents offered on the home page can be shown or hidden, and dragged into the order you like.
- **Multi-Agent Rooms & Seamless Handoffs:** Start a live chat with one agent, hand off mid-conversation to another agent when a usage limit is hit, or open a **Multi-Agent Room** with 2+ agents collaborating inside one conversation — each with its own **Model** and **Reasoning Effort**.
- **Three Ways to Work in a Room:**
  - *With a lead* — the lead writes a plan while the others give their ideas, then they review that plan: what is strong, what is weak, what would be better. The lead settles one final plan and you approve it, or write what to change. The lead alone does the work and the rest review it. Small changes skip the plan review.
    - Reviewers can also note improvements that are not needed for approval. The lead says what it thinks of each, and you tick the ones you want done.
    - If the lead runs out of quota, the next agent in your order takes over. New rooms start with this on; change it in the room settings.
  - *No lead* — each agent writes a plan without seeing the others, then they score the plans with no names on them and never score their own. Names come back once the scores are in. The author of the best plan does the work and the rest review it.
  - *Direct* — everyone simply answers you.
- **One Agent Edits at a Time:** In every mode only one agent is asked to change files, unless you give each its own files. If the project is a git repository, files that change during a discussion or review round are reported in the chat. Starting work in a folder where another chat is already working asks first.
- **Everyone Knows Who Is Speaking:** Every message an agent gets in a room names its sender and who it is for, together with who the agent itself is and who else is in the room. A reply that imitates the user's words cannot pass for them.
- **Messages Go Straight Out:** Type `@` to pick who you are talking to (one, several, or everyone). Codex, Claude and Antigravity read a message while they work; an agent that cannot, such as OpenCode, keeps its running work and reads the message when it finishes. In a one-agent chat such a message can also be sent at once.
- **Workspace Folder Picker:** Pick any local project folder right when starting a chat or room, with quick-access recent folders.
- **Built-in Hex Voice Dictation:** Native microphone button inside the chat composer wired directly to Hex's local `/dictations` API (with live level feedback and zero clipboard hijacking). Pressing Send while recording stops, transcribes and sends in one step.
- **Pending Approval Alerts:** Automatically surfaces agents waiting for permission or questions at the top of the window (plus native Windows desktop notifications when minimized to tray) with one-click Allow / Deny responses.
- **Several Projects at Once:** The list shows what each working chat is doing right now, rooms waiting for your approval stay on top, and chats that finished while you were elsewhere are marked until you open them. When the window is not in front, a Windows notification tells you that a chat finished, stopped early or ran out of quota.
- **Orca Opens and Closes with the App:** Orca starts in the background when Orca Control opens and stops when it closes; closing asks first if a chat is still working or waiting for a limit. Only what the app needs is kept running: Orca's hidden browser is closed, unused features are turned off, and quiet agents are closed after three minutes and resume on the next message. The full Orca window can still be opened anytime, and stale agent paths are repaired automatically after an agent updates.
- **Read-Only Archive Continuity:** Browse local Codex, Claude, OpenCode, and Antigravity archives without duplicating live Orca sessions — and continue any archived conversation in a new live session with real carried-over context.
- **100% Local & Private:** Zero external network calls, zero telemetry, zero hardcoded user paths, and zero modification of Orca application binaries.

---

## Requirements · المتطلبات

- **Windows 10 / 11** (uses built-in WebView2 and `winsqlite3.dll`)
- **Orca** installed locally
- To build from source: **Rust** (stable toolchain, 1.77+)

---

## Build & Run · البناء والتشغيل

```powershell
cd src-tauri
cargo build --release
```

The standalone executable is produced at:

```text
src-tauri\target\release\orca-control.exe
```

Double-click `orca-control.exe` (or pin a shortcut to your Desktop / Taskbar). Closing the window also closes Orca; a setting keeps both running in the Windows system tray instead.

---

## Architecture · الهيكل

```text
ui/                  Minimalist bilingual HTML/CSS/JS frontend (bundled into the executable)
ui/js/               core (state, helpers), side, mention, home, chat, popovers, voice, drag, main (events, start-up)
ui/icons/agents/     Agent logos
ui/fonts/            Open-source OFL fonts (IBM Plex Sans Arabic + Instrument Serif)
src-tauri/src/       Native Rust backend:
  orca_rpc.rs          Named-pipe RPC client, CLI runner, canonical operation envelopes
  orca_control.rs      Headless/Desktop lifecycle tied to the app, path auto-repair, low-RAM profile
  processes.rs         Finds, measures and ends Orca's processes through Windows
  limits.rs            Dynamic provider-agnostic usage limits + Codex local fallback
  sessions.rs          Live sessions, approval scanner, model catalogs, deduplicated archives
  rooms.rs             Multi-agent room orchestrator with shared cross-agent context
  guard.rs             Notices files changed in a round that should only talk (git projects)
  turns.rs             What an agent's turn is doing: running, finished, stopped, failed, limit reached
  auto_continue.rs     Waiting for a limit to reset, or switching to a backup agent
  storage.rs           Crash-safe saving and loading of the app's files
  live_tests.rs        Opt-in checks against a real Orca (ORCA_LIVE_WS=<folder>, --ignored)
  sqlite_win.rs        Zero-dependency wrapper around Windows winsqlite3.dll
  paths.rs             Dynamic OS path discovery (no hardcoded usernames)
  prefs.rs             Persistent user preferences (theme, language, pinned limits, hidden agents and their order, workspaces)
```

---

## License · الرخصة

[MIT License](LICENSE) · See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for bundled open-source font and library notices.
