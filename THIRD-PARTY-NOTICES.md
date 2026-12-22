# Third-Party Notices

Orca Control includes or links against the following open-source assets and libraries:

## Fonts (SIL Open Font License 1.1)

- **IBM Plex Sans Arabic** — Copyright © 2017–2024 IBM Corp. Licensed under the SIL Open Font License, Version 1.1.
- **Instrument Serif** — Copyright © 2023 The Instrument Serif Project Authors. Licensed under the SIL Open Font License, Version 1.1.

## Agent Logos

The logos in `ui/icons/agents/` are trademarks of their owners (OpenAI Codex, Anthropic Claude, Google Antigravity, OpenCode, Nous Research Hermes). They are shown only to identify each agent, are not covered by this project's license, and imply no endorsement.

## Rust & Tauri Ecosystem

- **Tauri** (`tauri`, `tauri-build`, `tauri-plugin-notification`, `tauri-plugin-single-instance`, `tauri-plugin-window-state`) — MIT / Apache-2.0
- **Serde & serde_json** — MIT / Apache-2.0
- **Tokio** — MIT
- **windows-sys** — MIT / Apache-2.0
- **sha2**, **hex**, **uuid**, **chrono**, **dirs**, **parking_lot**, **regex**, **percent-encoding** — MIT / Apache-2.0

## System Components

- Reads local SQLite stores read-only via Windows' built-in `winsqlite3.dll`.
- Communicates locally with an existing installation of **Orca** without modifying Orca application binaries.
