<div align="center">

<img src="src-tauri/icons/128x128.png" alt="" width="88">

# Orca Control

**Put several AI coding agents on the same task, and follow all your projects from one window.**

A small native Windows app on top of [Orca](https://github.com/stablyai/orca). It works with Codex, Claude, Antigravity, OpenCode and other agents Orca can open as a chat.

![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square)
![Rust and Tauri v2](https://img.shields.io/badge/Rust-Tauri%20v2-B7410E?style=flat-square)
[![License: MIT](https://img.shields.io/badge/License-MIT-3DA639?style=flat-square)](LICENSE)

[How a room works](#how-a-room-works) · [Features](#features) · [Install](#install) · [First chat](#first-chat) · [Privacy](#privacy) · [Development](#development)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/plan-light.png">
  <img src="docs/images/plan-dark.png" alt="The final plan from Codex, with points taken from Claude and Antigravity, waiting for approval" width="100%">
</picture>

<sub>A real room: Codex, Antigravity and Claude improving a small budget page. Names of private chats are blurred.</sub>

</div>

## Why

Different models are good at different things. Getting the best of several usually means copying one agent's answer into another's window, over and over. Orca Control does that part for you: the agents share one conversation, review each other's plans and work, and you make the decisions.

## How a room works

A room is one conversation with two or more agents. This is the usual path, with one agent as the lead:

1. **Discuss.** The lead writes a plan while the others give their ideas.
2. **Review the plan.** The others say what is strong, what is weak and what would be better.
3. **Approve.** The lead settles one final plan. You approve it, or write what to change.
4. **Work.** The lead does the work alone.
5. **Review the work.** The others check it, and the lead fixes what they find.
6. **Improve.** Reviewers can suggest extras. The lead gives its opinion on each, and you tick the ones you want.

Small changes skip the plan review. If the lead runs out of quota, the next agent in your order takes over.

There are three kinds of room:

| Room | Who plans | Who edits files | Good for |
| --- | --- | --- | --- |
| **With a lead** | The lead, reviewed by the others | The lead | Most work |
| **No lead** | Everyone, without seeing the other plans. They then score the plans with the names hidden, never their own | The author of the best plan | Choosing between different approaches |
| **Direct** | Nobody; each agent simply answers you | Nobody, unless you address one agent with `@` | Questions and second opinions |

<table>
  <tr>
    <td width="50%"><img src="docs/images/new-room.png" alt="Starting a room: three agents, the lead, a model and effort for each, and the task"></td>
    <td width="50%"><img src="docs/images/plan-review.png" alt="Claude reviewing the plan: what is strong, then the weak points in order of importance"></td>
  </tr>
  <tr>
    <td align="center"><sub><b>1.</b> Pick the agents, the lead, and a model and effort for each</sub></td>
    <td align="center"><sub><b>2.</b> The others review the plan</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/images/work.png" alt="Codex doing the approved work alone, with its progress in the chat"></td>
    <td width="50%"><img src="docs/images/ideas.png" alt="Reviewed and approved work, with ideas for improvement and the opinion of the lead on each"></td>
  </tr>
  <tr>
    <td align="center"><sub><b>3.</b> After your approval, the lead does the work</sub></td>
    <td align="center"><sub><b>4.</b> The work is approved, and you pick which ideas come next</sub></td>
  </tr>
</table>

## Features

### Follow several projects

- The list puts what needs you first, then what has just finished, then what is working, with the step each chat is on right now.
- Permission requests and questions from any agent appear at the top of the window, ready to answer.
- Windows notifications tell you when a chat finishes, stops early, runs out of quota or needs an answer while you are in another window.
- You are asked first before starting work in a folder where another chat is already working.

### Usage limits

- See how much of each provider's 5-hour and weekly limit is used, and when it resets.
- When a limit runs out, a chat can wait for the reset and continue by itself, or switch to a backup agent that gets the conversation so far.

### Talking to agents

- Type `@` to address one agent, several, or everyone.
- Codex, Claude and Antigravity read a new message while they work. Others, such as OpenCode, read it when they finish.
- Every message in a room says who wrote it and who it is for, so agents do not mix up you and each other.
- Dictate with the microphone button if [Hex](https://github.com/anomalyco/hex) is installed.
- Read old Codex, Claude, OpenCode and Antigravity chats, and continue any of them in a new one.

### Light on your PC

- Orca starts in the background with the app and closes with it, or both can stay in the system tray.
- Parts of Orca the app does not need are turned off, and idle agents are closed until your next message.
- The full Orca window is still one click away.

### Android companion app

- Control live chats, multi-agent rooms, plan approvals, permission prompts, improvement ideas, usage limits, and the Orca engine from Android (`android/`).
- Pair with one QR scan from the phone button at the bottom of the side list. Works on local Wi-Fi and remotely over Tailscale, rejecting public internet addresses.

The interface is available in English and Arabic, with dark and light themes.

## Install

There is no ready-made download yet, so you build the app from source. You need:

- Windows 10 or 11
- [Orca](https://orca.dev/download), with at least one agent signed in
- [Rust](https://rustup.rs) 1.77 or newer, with the MSVC toolchain

```powershell
git clone https://github.com/mahmoud-pixel7/orca-control.git
cd orca-control\src-tauri
cargo build --release
```

The app is one file, `src-tauri\target\release\orca-control.exe`. Move it wherever you like and open it.

## First chat

1. Open Orca Control. It starts Orca for you. The first time, it opens in Arabic: press **EN** at the top of the side list for English.
2. Pick one agent for a normal chat, or several for a room.
3. Choose the project folder, write what you need, and send it.
4. In a room, read the final plan and press **Approve and start**.

## Privacy

- Orca Control has no account and no telemetry, and makes no internet calls of its own. The agents still talk to their own providers, as they do in Orca.
- Rooms and settings are saved on your PC, in `%LOCALAPPDATA%\OrcaControl`.
- Orca's program files are never changed.

## Development

The backend is Rust with Tauri v2. The interface is plain HTML, CSS and JavaScript with no build step, and is packed into the executable.

```powershell
cd src-tauri
cargo test
```

Tests that talk to a real Orca are skipped by default. To run them, set `ORCA_LIVE_WS` to an empty folder. They use your agents' quota:

```powershell
$env:ORCA_LIVE_WS = "C:\path\to\empty-folder"
cargo test live_ -- --ignored --nocapture
```

<details>
<summary><b>Project layout</b></summary>

<br>

| Path | What it does |
| --- | --- |
| `ui/js/` | The interface: side list, home page, chat, mentions, popovers, dictation, drag and drop |
| `ui/i18n.js` | Every text on screen, in English and Arabic |
| `src-tauri/src/rooms.rs` | Runs rooms: discussion, plan review, work, review, ideas |
| `src-tauri/src/sessions.rs` | Live chats, permission requests, model lists, old chats |
| `src-tauri/src/turns.rs` | Tells whether an agent is running, finished, stopped, failed or out of quota |
| `src-tauri/src/limits.rs` | Usage limits of each provider |
| `src-tauri/src/auto_continue.rs` | Waits for a limit to reset, or switches to a backup agent |
| `src-tauri/src/guard.rs` | Notices files changed in a round that should only talk (git projects) |
| `src-tauri/src/orca_control.rs` | Starts and stops Orca, repairs agent paths, saves memory |
| `src-tauri/src/orca_rpc.rs` | Talks to Orca over its local pipe and command line |
| `src-tauri/src/processes.rs` | Finds, measures and ends Orca's processes |
| `src-tauri/src/hex_dictation.rs` | Dictation through Hex |
| `src-tauri/src/storage.rs`, `prefs.rs`, `paths.rs`, `sqlite_win.rs` | Saved files, settings, locations on disk, reading local databases |
| `src-tauri/src/live_tests.rs` | Tests against a real Orca |

</details>

## License

[MIT](LICENSE). Fonts, logos and libraries are listed in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

Orca Control is an independent project. It is not made or endorsed by Orca or by the makers of the agents it works with.
