# Orca Control · أوركا — مركز التحكم

A minimal, native Windows desktop control center for **Orca** AI agents — built with a **Rust + Tauri v2** core and a single-screen bilingual (**Arabic RTL / English LTR**) interface in **Dark** and **Light** themes.

مركز تحكم محلي وخفيف لوكلاء الذكاء الاصطناعي عبر **أوركا** — مبني بقلب **Rust** في نافذة ويندوز مستقلة (شاشة واحدة موحّدة تدعم العربي والإنجليزي، والوضع الفاتح والغامق، مع أيقونة في شريط المهام).

---

## Key Features · أهم المميزات

- **Single Unified Screen:** Conversations grouped by what needs you first, the limits left for every provider in the side column (show or hide any), and the chat itself.
- **Multi-Agent Rooms & Seamless Handoffs:** Start a live chat with one agent, hand off mid-conversation to another agent when a usage limit is hit, or open a **Multi-Agent Room** with 2+ agents collaborating inside one conversation — each with its own **Model** and **Reasoning Effort**.
- **Workspace Folder Picker:** Pick any local project folder right when starting a chat or room, with quick-access recent folders.
- **Built-in Hex Voice Dictation:** Native microphone button inside the chat composer wired directly to Hex's local `/dictations` API (with live level feedback and zero clipboard hijacking).
- **Pending Approval Alerts:** Automatically surfaces agents waiting for permission or questions at the top of the window (plus native Windows desktop notifications when minimized to tray) with one-click Allow / Deny responses.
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
ui/js/               core (state, helpers), side, home, chat, popovers, voice, main (events, start-up)
ui/fonts/            Open-source OFL fonts (IBM Plex Sans Arabic + Instrument Serif)
src-tauri/src/       Native Rust backend:
  orca_rpc.rs          Named-pipe RPC client, CLI runner, canonical operation envelopes
  orca_control.rs      Headless/Desktop lifecycle tied to the app, path auto-repair, low-RAM profile
  processes.rs         Finds, measures and ends Orca's processes through Windows
  limits.rs            Dynamic provider-agnostic usage limits + Codex local fallback
  sessions.rs          Live sessions, approval scanner, model catalogs, deduplicated archives
  rooms.rs             Multi-agent room orchestrator with shared cross-agent context
  turns.rs             What an agent's turn is doing: running, finished, stopped, failed, limit reached
  auto_continue.rs     Waiting for a limit to reset, or switching to a backup agent
  storage.rs           Crash-safe saving and loading of the app's files
  live_tests.rs        Opt-in checks against a real Orca (ORCA_LIVE_WS=<folder>, --ignored)
  sqlite_win.rs        Zero-dependency wrapper around Windows winsqlite3.dll
  paths.rs             Dynamic OS path discovery (no hardcoded usernames)
  prefs.rs             Persistent user preferences (theme, language, pinned limits, workspaces)
```

---

## License · الرخصة

[MIT License](LICENSE) · See [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) for bundled open-source font and library notices.
