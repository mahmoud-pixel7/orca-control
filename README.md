# Orca Control

A local desktop app (its own window + a desktop shortcut) for controlling Orca without changing any of the Orca app's own files.

## Download and run

Code → Download ZIP (and unzip it), or `git clone https://github.com/mahmoud-pixel7/orca-control.git`

Then double-click `start-dashboard.cmd`, and it opens at http://127.0.0.1:8790

Requirements: Windows, Python 3.12 (standard library only, nothing to install), and Orca itself must be installed, since this is a control panel for it.

## Starting

From the **Orca Control** shortcut on the desktop, or from:

```text
start-dashboard.cmd
```

The shortcut starts the local server hidden (pythonw) and opens a standalone Edge app window at `http://127.0.0.1:8790` with a separate profile. When you close the window, the server stops on its own.

To stop it manually at any time:

```text
stop-dashboard.cmd
```

## Screens

- **Chats:** all live Orca sessions in the side list, plus the agent archive saved on this computer (Codex / Claude / OpenCode / Antigravity), read-only.
  - **New chat:** pick the agent and write the first message. The session opens inside Orca and stays live here.
  - **Sending:** from the message box at the bottom. `Enter` to send and `Shift+Enter` for a new line.
  - **More than one agent in the same session:** change "Agent" under the message box before sending. The next message goes to the new agent and a switch marker is recorded in the chat, without leaving the session.
  - **Open in Orca:** takes you back to the same chat inside the Orca app.
  - **Archive:** clearly marked "read-only archive" with no sending, and has a "Continue in a new session" button.
- **Limits:** the real Codex numbers from Orca (Plus plan, last 5 hours, and the weekly limit) with the reset time. If Orca isn't running, the last numbers saved in the Codex file are shown, clearly marked as not live. Claude (needs sign-in), OpenCode Go (no subscription) and Antigravity (the agy tool isn't installed) show their real status with no made-up numbers.
- **Status:** Orca's connection and version, installed agents and which are ready, data sources, Orca's settings (read-only), and a button to start Orca if it's closed.

## Files

```text
server.py            Local server on 127.0.0.1:8790 only (Python 3.12 stdlib, no external libraries)
static/index.html    Interface structure
static/app.css       Styling (local Dubai fonts)
static/app.js        Interface logic (no external libraries)
static/fonts/        Dubai fonts (local only, not uploaded to the repo; the interface falls back to system fonts if they're missing)
static/favicon.ico + icon-*.png   App icon
start-dashboard.cmd / stop-dashboard.cmd
```

## Data sources

- Live Orca sessions, sending and switching: `orca.exe` + the runtime named pipe (`%APPDATA%\orca\orca-runtime.json`).
- Live limits: `orca account list --json`.
- Sessions saved in Orca: `%APPDATA%\orca\agent-session-domain.db` (read-only).
- Codex archive: `%USERPROFILE%\.codex\sessions` (read-only).
- Claude archive: `%USERPROFILE%\.claude\projects` (read-only).
- OpenCode archive: `%USERPROFILE%\.local\share\opencode\opencode.db` (read-only).
- Antigravity summaries: `%USERPROFILE%\.gemini\antigravity\conversation_summaries.db` (titles and stats only, no chat text).

## Notes

- Everything is local: no outside connections, no CDN, and no fonts from the internet.
- The app window's profile is in `%LOCALAPPDATA%\OrcaDashboard\app-profile`.
- The server log is in `server.log` next to `server.py`.
- Backups of any settings previously changed in Orca are kept in `Orca\backups\`.
- The interface fonts are left out of the repo on purpose, and the interface falls back to system fonts.
