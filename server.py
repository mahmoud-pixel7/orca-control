#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
Orca Control (local server, no external libraries).

Runs on 127.0.0.1 only, and connects:
  - The Orca app (CLI + the runtime named pipe) for live sessions, sending, and agent control
  - Orca accounts, to read the real limits (Codex and others)
  - Agent logs saved on this computer (Codex / Claude / OpenCode / Antigravity) as a read-only archive

No changes are made to the Orca app's files. Everything is local.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import secrets
import sqlite3
import subprocess
import sys
import threading
import time
import urllib.request
import uuid
import webbrowser
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any
from urllib.parse import parse_qs, unquote, urlparse

APP_NAME = "orca-dashboard"
VERSION = "0.2.0"
DEFAULT_PORT = 8790
HOST = "127.0.0.1"
MAX_TEXT = 16000

for _stream in (sys.stdout, sys.stderr):
    try:
        if _stream is not None:
            _stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, ValueError):
        pass

APP_DIR = Path(__file__).resolve().parent
STATIC_DIR = APP_DIR / "static"
LOG_FILE = APP_DIR / "server.log"

HOME = Path.home()
LOCALAPPDATA = Path(os.environ.get("LOCALAPPDATA", HOME / "AppData" / "Local"))
APPDATA = Path(os.environ.get("APPDATA", HOME / "AppData" / "Roaming"))

ORCA_CLI = LOCALAPPDATA / "Programs" / "orca" / "resources" / "bin" / "orca.exe"
ORCA_EXE = LOCALAPPDATA / "Programs" / "orca" / "Orca.exe"
ORCA_DB = APPDATA / "orca" / "profiles" / "local-default" / "profile-state.db"
ORCA_RUNTIME = APPDATA / "orca" / "orca-runtime.json"
ORCA_SESSION_DB = APPDATA / "orca" / "agent-session-domain.db"

CODEX_DIR = HOME / ".codex" / "sessions"
CLAUDE_DIR = HOME / ".claude" / "projects"
OPENCODE_DB = HOME / ".local" / "share" / "opencode" / "opencode.db"
ANTIGRAVITY_DB = HOME / ".gemini" / "antigravity" / "conversation_summaries.db"

ALLOWED_ARCHIVE_SOURCES = ("codex", "claude", "opencode", "antigravity")

AGENT_NAMES = {
    "codex": "Codex",
    "opencode2": "OpenCode 2",
    "opencode": "OpenCode",
    "claude": "Claude",
    "hermes": "Hermes",
    "antigravity": "Antigravity",
    "gemini": "Gemini",
}

FALLBACK_AGENTS = [
    {"id": "codex", "name": "Codex", "default": True},
    {"id": "opencode2", "name": "OpenCode 2", "default": False},
    {"id": "claude", "name": "Claude", "default": False},
    {"id": "hermes", "name": "Hermes", "default": False},
]

_HEARTBEAT_LOCK = threading.Lock()
LAST_HEARTBEAT = 0.0
BYE_AT = 0.0


def agent_name(agent: Any) -> str:
    return AGENT_NAMES.get(str(agent or ""), str(agent or "Agent"))


# ---------------------------------------------------------------------------
# General helpers
# ---------------------------------------------------------------------------


class TTLCache:
    def __init__(self) -> None:
        self._items: dict[str, tuple[float, Any]] = {}
        self._lock = threading.Lock()

    def get(self, key: str, ttl: float, loader, force: bool = False) -> Any:
        now = time.monotonic()
        with self._lock:
            item = self._items.get(key)
            if item and not force and now - item[0] < ttl:
                return item[1]
        value = loader()
        with self._lock:
            self._items[key] = (time.monotonic(), value)
        return value


CACHE = TTLCache()


def now_ms() -> int:
    return int(time.time() * 1000)


def log_line(message: str) -> None:
    try:
        if LOG_FILE.exists() and LOG_FILE.stat().st_size > 300_000:
            LOG_FILE.write_text("", encoding="utf-8")
        stamp = datetime.now().strftime("%Y-%m-%d %H:%M:%S")
        with LOG_FILE.open("a", encoding="utf-8") as fh:
            fh.write(f"[{stamp}] {message}\n")
    except Exception:
        pass


def parse_iso_ms(value: Any) -> int | None:
    if not isinstance(value, str) or not value.strip():
        return None
    text = value.strip().replace("Z", "+00:00")
    try:
        dt = datetime.fromisoformat(text)
        if dt.tzinfo is None:
            dt = dt.replace(tzinfo=timezone.utc)
        return int(dt.timestamp() * 1000)
    except (ValueError, OSError):
        return None


def parse_dt_ms(value: Any) -> int | None:
    if not isinstance(value, str) or not value.strip():
        return None
    text = value.strip()
    text = re.sub(r"(\.\d{6})\d+", r"\1", text)
    try:
        dt = datetime.fromisoformat(text)
        if dt.tzinfo is None:
            dt = dt.replace(tzinfo=timezone.utc)
        return int(dt.timestamp() * 1000)
    except (ValueError, OSError):
        return None


def file_mtime_ms(path: Path) -> int:
    try:
        return int(path.stat().st_mtime * 1000)
    except OSError:
        return now_ms()


def clean_text(value: Any, limit: int = 120) -> str:
    if not isinstance(value, str):
        return ""
    text = re.sub(r"\s+", " ", value).strip()
    if len(text) > limit:
        text = text[: max(1, limit - 1)].rstrip() + "…"
    return text


def read_head_lines(path: Path, max_bytes: int = 1_500_000) -> list[str]:
    with path.open("rb") as fh:
        data = fh.read(max_bytes)
    text = data.decode("utf-8", errors="replace")
    lines = text.splitlines()
    if len(data) >= max_bytes and lines and not text.endswith(("\n", "\r")):
        lines.pop()
    return lines


def read_tail_lines(path: Path, max_bytes: int = 1_500_000) -> list[str]:
    size = path.stat().st_size
    with path.open("rb") as fh:
        if size > max_bytes:
            fh.seek(size - max_bytes)
            text = fh.read().decode("utf-8", errors="replace")
            lines = text.splitlines()
            if lines:
                lines = lines[1:]
            return lines
        return fh.read().decode("utf-8", errors="replace").splitlines()


def iter_json_lines(lines: list[str]):
    for line in lines:
        line = line.strip()
        if not line:
            continue
        try:
            value = json.loads(line)
        except (json.JSONDecodeError, UnicodeDecodeError):
            continue
        if isinstance(value, dict):
            yield value


def content_text(content: Any) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts: list[str] = []
        for item in content:
            if not isinstance(item, dict):
                continue
            if item.get("type") in ("input_text", "output_text", "text"):
                text = item.get("text")
                if isinstance(text, str) and text.strip():
                    parts.append(text)
        return "\n".join(parts)
    return ""


def is_real_prompt(text: str) -> bool:
    value = text.strip()
    if len(value) < 2:
        return False
    low = value.lower()
    if low.startswith("# agents.md"):
        return False
    if low.startswith("<environment_context>") or "<environment_context>" in low[:200]:
        return False
    if low.startswith("<user_instructions>") or low.startswith("# instructions"):
        return False
    if low.startswith("<permissions instructions>") or low.startswith("<collaboration_mode>"):
        return False
    if low.startswith("# agents.md instructions"):
        return False
    return True


def title_from_prompt(text: str, limit: int = 110) -> str:
    value = re.sub(r"\\+(?=\s|>)", " ", text)
    value = re.sub(r"\s+", " ", value).strip()
    value = value.lstrip("> ").strip()
    value = re.sub(r"^[-*]\s+", "", value)
    if len(value) > limit:
        value = value[: max(1, limit - 1)].rstrip() + "…"
    return value


def path_label(value: Any) -> str:
    if not isinstance(value, str) or not value.strip():
        return ""
    text = value.strip()
    try:
        if text.lower().startswith("file://"):
            text = unquote(urlparse(text).path)
            if re.match(r"^/[a-zA-Z]:/", text):
                text = text[1:]
    except Exception:
        pass
    text = text.replace("\\", "/").rstrip("/")
    candidate = Path(text)
    try:
        if candidate.resolve() == HOME.resolve():
            return "~"
    except OSError:
        pass
    return candidate.name or text


def sqlite_ro(path: Path, timeout: float = 2.0) -> sqlite3.Connection:
    uri = path.resolve().as_uri() + "?mode=ro"
    con = sqlite3.connect(uri, uri=True, timeout=timeout)
    con.row_factory = sqlite3.Row
    return con


def run_orca_json(args: list[str], timeout: float = 10.0) -> dict[str, Any]:
    if not ORCA_CLI.exists():
        raise RuntimeError("Orca CLI wasn't found in its usual location.")
    creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0) if os.name == "nt" else 0
    try:
        proc = subprocess.run(
            [str(ORCA_CLI), *args],
            capture_output=True,
            stdin=subprocess.DEVNULL,
            timeout=timeout,
            creationflags=creationflags,
        )
    except subprocess.TimeoutExpired:
        raise RuntimeError("Orca took too long to respond. Try again.")
    text = (proc.stdout or b"").decode("utf-8", errors="replace").lstrip("\ufeff").strip()
    if not text:
        err = (proc.stderr or b"").decode("utf-8", errors="replace").strip()
        raise RuntimeError(err or f"Orca returned an empty response (code {proc.returncode}).")
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        start = text.find("{")
        end = text.rfind("}")
        if start >= 0 and end > start:
            try:
                return json.loads(text[start : end + 1])
            except json.JSONDecodeError:
                pass
        raise RuntimeError(clean_text(text, 240))


def cli_result(data: Any) -> dict[str, Any]:
    if not isinstance(data, dict):
        raise RuntimeError("Couldn't understand Orca's response.")
    if data.get("ok") is False:
        err = data.get("error") if isinstance(data.get("error"), dict) else {}
        raise RuntimeError(str(err.get("message") or err.get("code") or "Orca rejected the command."))
    result = data.get("result")
    if isinstance(result, dict):
        return result
    return {}


def error_text(exc: Exception) -> str:
    text = str(exc).strip() or exc.__class__.__name__
    return clean_text(text, 300)


# ---------------------------------------------------------------------------
# Orca: runtime RPC
# ---------------------------------------------------------------------------


def _runtime_meta() -> tuple[dict[str, Any], str, str]:
    try:
        meta = json.loads(ORCA_RUNTIME.read_text(encoding="utf-8"))
    except Exception:
        raise RuntimeError("Orca is not running (no runtime connection file).")
    if not isinstance(meta, dict):
        raise RuntimeError("Orca's connection file couldn't be read.")
    pipe = ""
    for transport in meta.get("transports") or []:
        if isinstance(transport, dict) and transport.get("kind") == "named-pipe" and transport.get("endpoint"):
            pipe = str(transport["endpoint"])
            break
    if not pipe:
        raise RuntimeError("Orca is not running (no named pipe).")
    return meta, pipe, str(meta.get("authToken") or "")


class _TransportError(Exception):
    pass


_RPC_LOCK = threading.Lock()


def _runtime_rpc_once(method: str, params: dict[str, Any] | None, timeout: float) -> dict[str, Any]:
    meta, pipe, token = _runtime_meta()
    req = {
        "id": "dash-" + uuid.uuid4().hex[:12],
        "authToken": token,
        "orchestrationContractVersion": 1,
        "method": method,
        "params": params or {},
    }
    try:
        fh = open(pipe, "r+b", buffering=0)
    except OSError as exc:
        raise _TransportError(str(exc))
    chunks: list[bytes] = []

    # Write the request first, before starting to read: a synchronous read on the same handle blocks the write.
    try:
        fh.write((json.dumps(req, ensure_ascii=False) + "\n").encode("utf-8"))
    except OSError as exc:
        try:
            fh.close()
        except Exception:
            pass
        raise _TransportError(str(exc))

    def reader() -> None:
        try:
            buf = b""
            while b"\n" not in buf:
                chunk = fh.read(65536)
                if not chunk:
                    break
                buf += chunk
            chunks.append(buf)
        except Exception:
            pass

    thread = threading.Thread(target=reader, daemon=True)
    thread.start()
    thread.join(timeout)
    if thread.is_alive():
        # No reply in time: leave the handle to the (daemon) thread instead of closing it and hanging the server.
        raise RuntimeError("Orca didn't respond in time.")
    try:
        fh.close()
    except Exception:
        pass
    if not chunks or not chunks[0]:
        raise _TransportError("empty response")
    line = chunks[0].split(b"\n", 1)[0]
    try:
        resp = json.loads(line.decode("utf-8", "replace"))
    except Exception:
        raise RuntimeError("Couldn't understand Orca's internal response.")
    if not isinstance(resp, dict):
        raise RuntimeError("Couldn't understand Orca's internal response.")
    if not resp.get("ok"):
        err = resp.get("error") if isinstance(resp.get("error"), dict) else {}
        raise RuntimeError(str(err.get("message") or err.get("code") or "Orca rejected the request."))
    result = resp.get("result")
    return result if isinstance(result, dict) else {}


def runtime_rpc(method: str, params: dict[str, Any] | None = None, timeout: float = 8.0) -> dict[str, Any]:
    with _RPC_LOCK:
        last: Exception | None = None
        for attempt in range(3):
            try:
                return _runtime_rpc_once(method, params, timeout)
            except _TransportError as exc:
                last = exc
                time.sleep(0.12 + attempt * 0.1)
        log_line(f"runtime transport failed [{method}]: {last}")
        raise RuntimeError("Can't reach Orca right now. Try again.")


def runtime_action(method: str, params: dict[str, Any], timeout: float = 10.0) -> dict[str, Any]:
    result = runtime_rpc(method, params, timeout)
    if isinstance(result, dict) and result.get("ok") is False:
        refusal = result.get("refusal") if isinstance(result.get("refusal"), dict) else {}
        raise RuntimeError(str(refusal.get("message") or refusal.get("code") or "Orca rejected the operation."))
    return result


def _canonical(value: Any) -> Any:
    if isinstance(value, list):
        return [_canonical(v) for v in value]
    if isinstance(value, dict):
        return {k: _canonical(v) for k, v in sorted(value.items()) if v is not None}
    return value


def _operation_fingerprint(payload: dict[str, Any]) -> str:
    text = json.dumps(_canonical(payload), separators=(",", ":"), ensure_ascii=False)
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


def set_target_agent(session_id: str, agent: str) -> dict[str, Any]:
    """Route the next message to a specific agent within the same session (same agent = cancel any pending switch)."""
    payload = {
        "method": "agentSession.setTargetSelection",
        "sessionId": session_id,
        "fields": {"targetSelection": {"agent": agent}},
    }
    envelope = {
        "sessionId": session_id,
        "clientOperationId": f"{now_ms()}-{secrets.token_hex(16)}",
        "expectedRuntimeFence": None,
        "payloadFingerprint": _operation_fingerprint(payload),
    }
    return runtime_action(
        "agentSession.setTargetSelection",
        {"envelope": envelope, "targetSelection": {"agent": agent}},
        timeout=10.0,
    )


# ---------------------------------------------------------------------------
# Orca: status, accounts, settings and agents
# ---------------------------------------------------------------------------


def load_status() -> dict[str, Any]:
    try:
        data = run_orca_json(["status", "--json"], timeout=8.0)
        result = data.get("result") if isinstance(data.get("result"), dict) else {}
        app = result.get("app") if isinstance(result.get("app"), dict) else {}
        runtime = result.get("runtime") if isinstance(result.get("runtime"), dict) else {}
        return {
            "running": bool(app.get("running")),
            "reachable": bool(runtime.get("reachable")),
            "state": runtime.get("state") or "unknown",
            "version": runtime.get("appVersion"),
            "pid": app.get("pid"),
            "runtimeId": runtime.get("runtimeId"),
            "error": None,
        }
    except Exception as exc:
        return {
            "running": False,
            "reachable": False,
            "state": "not_running",
            "version": None,
            "pid": None,
            "runtimeId": None,
            "error": error_text(exc),
        }


def load_accounts() -> dict[str, Any]:
    try:
        data = run_orca_json(["account", "list", "--json"], timeout=12.0)
        result = data.get("result") if isinstance(data.get("result"), dict) else {}
        return {"ok": True, "data": result, "error": None}
    except Exception as exc:
        return {"ok": False, "data": {}, "error": error_text(exc)}


_INSTALLED_GOOD: list[dict[str, Any]] | None = None


def load_installed() -> dict[str, Any]:
    global _INSTALLED_GOOD
    try:
        result = cli_result(run_orca_json(["agent", "installed", "--json"], timeout=8.0))
        rows: list[dict[str, Any]] = []
        for row in result.get("agents") or []:
            if isinstance(row, dict) and row.get("id"):
                aid = str(row["id"])
                rows.append(
                    {
                        "id": aid,
                        "name": str(row.get("name") or agent_name(aid)),
                        "default": bool(row.get("default")),
                    }
                )
        if not rows:
            raise RuntimeError("The agent list is empty.")
        _INSTALLED_GOOD = rows
        return {"ok": True, "agents": rows, "error": None}
    except Exception as exc:
        return {"ok": False, "agents": _INSTALLED_GOOD or list(FALLBACK_AGENTS), "error": error_text(exc)}


def load_settings() -> dict[str, Any]:
    keys = [
        "nativeChatAutoContinueAfterUsageLimit",
        "keepComputerAwakeWhileAgentsRun",
        "agentDefaultSurface",
    ]
    try:
        con = sqlite_ro(ORCA_DB)
        try:
            row = con.execute(
                "select payload from profile_state_documents where domain = 'settings'"
            ).fetchone()
        finally:
            con.close()
        if not row:
            raise RuntimeError("Orca settings not found.")
        data = json.loads(row["payload"])
        return {"ok": True, "data": {key: data.get(key) for key in keys}, "error": None}
    except Exception as exc:
        return {"ok": False, "data": {}, "error": error_text(exc)}


def get_status(force: bool = False) -> dict[str, Any]:
    return CACHE.get("orca:status", 4.0, load_status, force)


def get_accounts(force: bool = False) -> dict[str, Any]:
    return CACHE.get("orca:accounts", 12.0, load_accounts, force)


def get_installed(force: bool = False) -> dict[str, Any]:
    return CACHE.get("orca:installed", 90.0, load_installed, force)


def get_settings(force: bool = False) -> dict[str, Any]:
    return CACHE.get("orca:settings", 30.0, load_settings, force)


def claude_unauthorized(accounts: dict[str, Any]) -> bool:
    if not accounts.get("ok"):
        return False
    data = accounts.get("data") if isinstance(accounts.get("data"), dict) else {}
    claude = data.get("claude") if isinstance(data.get("claude"), dict) else {}
    rate_limits = data.get("rateLimits") if isinstance(data.get("rateLimits"), dict) else {}
    limit = rate_limits.get("claude") if isinstance(rate_limits.get("claude"), dict) else {}
    failure = ((limit.get("usageMetadata") or {}) if isinstance(limit.get("usageMetadata"), dict) else {}).get("failureKind")
    return claude.get("systemDefaultNeedsSignIn") == "missing" or failure == "missing-credentials"


_AGENT_AVAIL_GOOD: dict[str, tuple[bool, str]] = {}


def set_agent_availability_cache(agent_id: str, available: bool, note: str) -> None:
    _AGENT_AVAIL_GOOD[agent_id] = (available, note)


def get_agent_availability_cache(agent_id: str) -> tuple[bool, str] | None:
    return _AGENT_AVAIL_GOOD.get(agent_id)


def agent_availability(agent_id: str, accounts: dict[str, Any]) -> tuple[bool, str]:
    if agent_id == "claude" and claude_unauthorized(accounts):
        return False, "Needs sign-in from Claude Code."
    return True, ""


# ---------------------------------------------------------------------------
# Limits (Codex and others)
# ---------------------------------------------------------------------------


def limit_window(value: Any) -> dict[str, Any] | None:
    if not isinstance(value, dict):
        return None
    percent = value.get("usedPercent")
    if isinstance(percent, bool) or not isinstance(percent, (int, float)):
        percent = None
    resets = value.get("resetsAt")
    if isinstance(resets, bool) or not isinstance(resets, (int, float)):
        resets = None
    minutes = value.get("windowMinutes")
    if isinstance(minutes, bool) or not isinstance(minutes, (int, float)):
        minutes = None
    reset_desc = value.get("resetDescription")
    return {
        "usedPercent": float(percent) if percent is not None else None,
        "windowMinutes": int(minutes) if minutes is not None else None,
        "resetsAt": int(resets) if resets is not None else None,
        "resetDescription": str(reset_desc) if isinstance(reset_desc, str) and reset_desc else None,
    }


def codex_file_window(value: Any) -> dict[str, Any] | None:
    """A limits window from the Codex file: keys are snake_case and times are in seconds, so convert them to Orca's shape (ms)."""
    if not isinstance(value, dict):
        return None

    def pick(*names: str) -> Any:
        for name in names:
            if name in value and value[name] is not None:
                return value[name]
        return None

    percent = pick("usedPercent", "used_percent")
    minutes = pick("windowMinutes", "window_minutes")
    resets = pick("resetsAt", "resets_at")
    if isinstance(resets, (int, float)) and not isinstance(resets, bool) and resets < 100_000_000_000:
        resets = resets * 1000
    reset_desc = pick("resetDescription", "reset_description")
    out = limit_window(
        {
            "usedPercent": percent,
            "windowMinutes": minutes,
            "resetsAt": resets,
            "resetDescription": reset_desc,
        }
    )
    return out


def codex_rate_limit_fallback() -> dict[str, Any]:
    """Last limits snapshot saved in the Codex file, shown clearly as old data when Orca is closed."""
    try:
        for path in codex_files(limit=5):
            for obj in reversed(list(iter_json_lines(read_tail_lines(path, 3_000_000)))):
                payload = obj.get("payload") if isinstance(obj.get("payload"), dict) else {}
                if obj.get("type") != "event_msg" or payload.get("type") != "token_count":
                    continue
                limits = payload.get("rate_limits")
                if not isinstance(limits, dict):
                    continue
                primary = limits.get("primary") if isinstance(limits.get("primary"), dict) else {}
                secondary = limits.get("secondary") if isinstance(limits.get("secondary"), dict) else {}
                session_win = codex_file_window(primary)
                weekly_win = codex_file_window(secondary)
                if not ((session_win and session_win.get("usedPercent") is not None) or (weekly_win and weekly_win.get("usedPercent") is not None)):
                    continue
                return {
                    "available": True,
                    "live": False,
                    "stale": True,
                    "source": "codex-file",
                    "plan": str(limits.get("plan_type") or limits.get("planType") or "").title() or None,
                    "session": session_win,
                    "weekly": weekly_win,
                    "updatedAt": parse_iso_ms(obj.get("timestamp")),
                    "error": None,
                    "note": "",
                }
    except Exception:
        pass
    return {
        "available": False,
        "live": False,
        "stale": True,
        "source": "codex-file",
        "plan": None,
        "session": None,
        "weekly": None,
        "updatedAt": None,
        "error": "No saved limits snapshot in the Codex files.",
        "note": "",
    }


def _empty_limit(error: str | None = None) -> dict[str, Any]:
    return {
        "available": False,
        "live": False,
        "stale": False,
        "source": None,
        "status": "unavailable",
        "plan": None,
        "session": None,
        "weekly": None,
        "updatedAt": None,
        "error": error,
        "note": "",
    }


def build_limits(accounts: dict[str, Any], orca_running: bool) -> dict[str, Any]:
    data = accounts.get("data") if accounts.get("ok") and isinstance(accounts.get("data"), dict) else {}
    rate_limits = data.get("rateLimits") if isinstance(data.get("rateLimits"), dict) else {}

    # ---- Codex ----
    codex: dict[str, Any]
    live_codex: dict[str, Any] | None = None
    codex_error: str | None = None
    if accounts.get("ok"):
        raw = rate_limits.get("codex") if isinstance(rate_limits.get("codex"), dict) else None
        if raw and raw.get("status") == "ok":
            live_codex = {
                "available": True,
                "live": True,
                "stale": False,
                "source": "orca",
                "status": "ok",
                "plan": str(raw.get("planType") or "").title() or None,
                "session": limit_window(raw.get("session")),
                "weekly": limit_window(raw.get("weekly")),
                "updatedAt": raw.get("updatedAt"),
                "error": None,
                "note": "",
            }
        elif raw and raw.get("error"):
            codex_error = clean_text(raw.get("error"), 220)
    else:
        codex_error = accounts.get("error")
    if live_codex is not None:
        codex = live_codex
    else:
        fallback = codex_rate_limit_fallback()
        if fallback.get("available"):
            if not orca_running:
                fallback["note"] = "Orca is not running — these are the last saved numbers from the Codex file, not a live reading."
            elif not accounts.get("ok"):
                fallback["note"] = "Reading the Orca account failed — these are the last saved numbers from the Codex file, not a live reading."
            else:
                fallback["note"] = "Orca didn't return live limits — these are the last saved numbers from the Codex file."
            fallback["error"] = None
            codex = fallback
        else:
            codex = _empty_limit(codex_error or fallback.get("error") or "Codex limits aren't available.")
            codex["stale"] = False

    # ---- Claude ----
    claude = _empty_limit()
    raw_claude = rate_limits.get("claude") if isinstance(rate_limits.get("claude"), dict) else {}
    claude_meta = data.get("claude") if isinstance(data.get("claude"), dict) else {}
    if raw_claude.get("status") == "ok":
        claude.update(
            {
                "available": True,
                "live": True,
                "source": "orca",
                "status": "ok",
                "session": limit_window(raw_claude.get("session")),
                "weekly": limit_window(raw_claude.get("weekly")),
                "updatedAt": raw_claude.get("updatedAt"),
            }
        )
    elif claude_unauthorized(accounts) or claude_meta.get("systemDefaultNeedsSignIn") == "missing":
        claude.update(
            {
                "status": "signin",
                "error": "Not signed in.",
                "updatedAt": raw_claude.get("updatedAt"),
                "note": "Sign in to Claude Code from the app or the CLI, and the limits will show up here.",
            }
        )
    elif not accounts.get("ok"):
        claude.update({"status": "unavailable", "error": accounts.get("error"), "note": "Orca is not running, so Claude limits can't be read."})
    else:
        claude.update(
            {
                "status": "unavailable",
                "error": clean_text(raw_claude.get("error") or "Claude limits aren't available.", 240),
                "updatedAt": raw_claude.get("updatedAt"),
            }
        )

    # ---- OpenCode Go ----
    opencode = _empty_limit()
    raw_go = rate_limits.get("opencodeGo") if isinstance(rate_limits.get("opencodeGo"), dict) else {}
    go_error = str(raw_go.get("error") or "")
    if raw_go.get("status") == "ok":
        opencode.update(
            {
                "available": True,
                "live": True,
                "source": "orca",
                "status": "ok",
                "plan": "Go",
                "session": limit_window(raw_go.get("session")),
                "weekly": limit_window(raw_go.get("weekly")),
                "updatedAt": raw_go.get("updatedAt"),
            }
        )
    elif "no OpenCode Go subscription" in go_error:
        opencode.update(
            {
                "status": "no-subscription",
                "updatedAt": raw_go.get("updatedAt"),
                "error": "This account isn't subscribed to OpenCode Go.",
                "note": "No Go subscription on this account, so there are no limits for Orca to read. OpenCode chats work normally.",
            }
        )
    elif not accounts.get("ok"):
        opencode.update({"error": accounts.get("error"), "note": "Orca is not running, so OpenCode Go limits can't be read."})
    else:
        opencode.update({"status": "unavailable", "error": clean_text(go_error or "OpenCode Go limits aren't available.", 240)})

    # ---- Antigravity ----
    antigravity = _empty_limit()
    raw_ag = rate_limits.get("antigravity") if isinstance(rate_limits.get("antigravity"), dict) else {}
    ag_meta = data.get("antigravity") if isinstance(data.get("antigravity"), dict) else {}
    if raw_ag.get("status") == "ok":
        antigravity.update(
            {
                "available": True,
                "live": True,
                "source": "orca",
                "status": "ok",
                "session": limit_window(raw_ag.get("session")),
                "weekly": limit_window(raw_ag.get("weekly")),
                "updatedAt": raw_ag.get("updatedAt"),
            }
        )
    elif accounts.get("ok") and ag_meta.get("agyInstalled") is False:
        antigravity.update(
            {
                "status": "setup",
                "error": clean_text(raw_ag.get("error") or "The agy tool isn't installed.", 240),
                "note": "The Antigravity CLI (agy) isn't installed, so running it and its limits are unavailable. Installing it needs your permission.",
            }
        )
    elif not accounts.get("ok"):
        antigravity.update({"error": accounts.get("error"), "note": "Orca is not running, so Antigravity limits can't be read."})
    else:
        antigravity.update(
            {
                "status": "unavailable",
                "error": clean_text(raw_ag.get("error") or "Antigravity limits aren't available.", 240),
                "updatedAt": raw_ag.get("updatedAt"),
            }
        )

    return {
        "generatedAt": now_ms(),
        "codex": codex,
        "claude": claude,
        "opencodeGo": opencode,
        "antigravity": antigravity,
    }


# ---------------------------------------------------------------------------
# Saved agent logs (read-only archive)
# ---------------------------------------------------------------------------


def codex_files(limit: int = 10) -> list[Path]:
    if not CODEX_DIR.exists():
        return []
    files = [path for path in CODEX_DIR.rglob("*.jsonl") if path.is_file()]
    files.sort(key=lambda path: path.stat().st_mtime, reverse=True)
    return files[:limit]


def codex_chat(path: Path) -> dict[str, Any]:
    title = ""
    cwd = ""
    model = ""
    last_reply = ""
    last_seen = file_mtime_ms(path)
    for obj in iter_json_lines(read_head_lines(path, 1_500_000)):
        obj_type = obj.get("type")
        payload = obj.get("payload") if isinstance(obj.get("payload"), dict) else {}
        if obj_type == "session_meta":
            cwd = payload.get("cwd") or cwd
            continue
        if (
            obj_type == "response_item"
            and payload.get("type") == "message"
            and payload.get("role") == "user"
        ):
            text = content_text(payload.get("content"))
            if is_real_prompt(text):
                title = title_from_prompt(text)
                break
    for obj in iter_json_lines(read_tail_lines(path, 1_500_000)):
        payload = obj.get("payload") if isinstance(obj.get("payload"), dict) else {}
        stamp = parse_iso_ms(obj.get("timestamp"))
        if stamp and stamp > last_seen:
            last_seen = stamp
        if obj.get("type") == "token_usage_record":
            value = payload.get("model")
            if isinstance(value, str) and value:
                model = value
        if obj.get("type") == "event_msg" and payload.get("type") == "task_complete":
            value = payload.get("last_agent_message")
            if isinstance(value, str) and value.strip():
                last_reply = clean_text(value, 200)
    if not title:
        title = clean_text(path.stem.replace("rollout-", ""), 90)
    try:
        rel = path.relative_to(CODEX_DIR).as_posix()
    except ValueError:
        rel = path.name
    return {
        "id": "codex:" + rel,
        "source": "codex",
        "agent": "codex",
        "live": False,
        "readOnly": True,
        "title": title,
        "updatedAt": last_seen,
        "workspace": path_label(cwd),
        "model": clean_text(model, 60),
        "lastMessage": last_reply,
    }


def load_codex_archive() -> tuple[list[dict[str, Any]], str | None]:
    try:
        items = []
        for path in codex_files(10):
            try:
                items.append(codex_chat(path))
            except Exception:
                continue
        return items, None
    except Exception as exc:
        return [], error_text(exc)


def claude_files(limit: int = 10) -> list[Path]:
    if not CLAUDE_DIR.exists():
        return []
    files = [path for path in CLAUDE_DIR.rglob("*.jsonl") if path.is_file()]
    files.sort(key=lambda path: path.stat().st_mtime, reverse=True)
    return files[:limit]


def claude_project_name(path: Path) -> str:
    name = path.parent.name
    match = re.search(r"-Downloads-(.+)$", name)
    if match:
        name = match.group(1)
    return name.replace("-", " ").strip()


def claude_chat(path: Path) -> dict[str, Any]:
    title = ""
    last_prompt = ""
    first_prompt = ""
    last_seen = file_mtime_ms(path)
    for obj in iter_json_lines(read_head_lines(path, 1_200_000)):
        obj_type = obj.get("type")
        if obj_type == "custom-title":
            value = obj.get("customTitle")
            if isinstance(value, str) and value.strip():
                title = clean_text(value, 110)
        elif obj_type == "last-prompt":
            value = obj.get("lastPrompt")
            if isinstance(value, str) and value.strip():
                last_prompt = value
        elif obj_type == "user" and not obj.get("isMeta") and not obj.get("isSidechain") and not first_prompt:
            message = obj.get("message") if isinstance(obj.get("message"), dict) else {}
            text = claude_message_text(message.get("content"))
            if is_real_prompt(text):
                first_prompt = text
    for obj in iter_json_lines(read_tail_lines(path, 700_000)):
        obj_type = obj.get("type")
        if obj_type == "custom-title":
            value = obj.get("customTitle")
            if isinstance(value, str) and value.strip():
                title = clean_text(value, 110)
        elif obj_type == "last-prompt":
            value = obj.get("lastPrompt")
            if isinstance(value, str) and value.strip():
                last_prompt = value
    if not title:
        title = title_from_prompt(last_prompt) or title_from_prompt(first_prompt)
    if not title:
        title = claude_project_name(path) or "Claude chat"
    try:
        rel = path.relative_to(CLAUDE_DIR).as_posix()
    except ValueError:
        rel = path.name
    if rel.endswith(".jsonl"):
        rel = rel[: -len(".jsonl")]
    return {
        "id": "claude:" + rel,
        "source": "claude",
        "agent": "claude",
        "live": False,
        "readOnly": True,
        "title": title,
        "updatedAt": last_seen,
        "workspace": claude_project_name(path),
        "model": "",
        "lastMessage": "",
    }


def load_claude_archive() -> tuple[list[dict[str, Any]], str | None]:
    try:
        items = []
        for path in claude_files(10):
            try:
                items.append(claude_chat(path))
            except Exception:
                continue
        return items, None
    except Exception as exc:
        return [], error_text(exc)


def opencode_model(value: Any) -> str:
    if not isinstance(value, str) or not value.strip():
        return ""
    try:
        parsed = json.loads(value)
        if isinstance(parsed, dict):
            model = parsed.get("id") or parsed.get("modelID") or ""
            if isinstance(model, str):
                return clean_text(model, 60)
    except json.JSONDecodeError:
        pass
    return clean_text(value, 60)


def opencode_title(value: Any) -> str:
    title = clean_text(value, 110)
    if not title or title.lower().startswith("new session -"):
        return "New session"
    return title


def load_opencode_archive() -> tuple[list[dict[str, Any]], str | None]:
    try:
        if not OPENCODE_DB.exists():
            return [], "OpenCode database not found."
        con = sqlite_ro(OPENCODE_DB, timeout=3.0)
        try:
            rows = con.execute(
                """
                select id, title, time_updated, directory, model
                from session_v2
                where parent_id is null and time_archived is null
                order by time_updated desc
                limit 10
                """
            ).fetchall()
        finally:
            con.close()
        items = []
        for row in rows:
            items.append(
                {
                    "id": "opencode:" + str(row["id"]),
                    "source": "opencode",
                    "agent": "opencode",
                    "live": False,
                    "readOnly": True,
                    "title": opencode_title(row["title"]),
                    "updatedAt": int(row["time_updated"] or 0),
                    "workspace": path_label(row["directory"]),
                    "model": opencode_model(row["model"]),
                    "lastMessage": "",
                }
            )
        return items, None
    except Exception as exc:
        return [], error_text(exc)


def antigravity_where(value: Any) -> str:
    if not isinstance(value, str) or not value.strip():
        return ""
    try:
        parsed = json.loads(value)
        if isinstance(parsed, list) and parsed:
            return path_label(parsed[0])
    except json.JSONDecodeError:
        pass
    return ""


def load_antigravity_archive() -> tuple[list[dict[str, Any]], str | None]:
    try:
        if not ANTIGRAVITY_DB.exists():
            return [], "Antigravity database not found."
        con = sqlite_ro(ANTIGRAVITY_DB, timeout=3.0)
        try:
            rows = con.execute(
                """
                select conversation_id, title, preview, step_count, last_modified_time,
                       workspace_uris, status, agent_name
                from conversation_summaries
                where title != ''
                  and (parent_conversation_id is null or parent_conversation_id = '')
                order by last_modified_time desc
                limit 8
                """
            ).fetchall()
        finally:
            con.close()
        items = []
        for row in rows:
            items.append(
                {
                    "id": "antigravity:" + str(row["conversation_id"]),
                    "source": "antigravity",
                    "agent": "antigravity",
                    "live": False,
                    "readOnly": True,
                    "title": clean_text(row["title"], 110),
                    "updatedAt": parse_dt_ms(row["last_modified_time"]),
                    "workspace": antigravity_where(row["workspace_uris"]),
                    "model": clean_text(row["agent_name"] or "", 40),
                    "lastMessage": clean_text(row["preview"] or "", 160),
                    "stepCount": int(row["step_count"] or 0),
                    "running": row["status"] == "CASCADE_RUN_STATUS_RUNNING",
                }
            )
        return items, None
    except Exception as exc:
        return [], error_text(exc)


ARCHIVE_LOADERS = [
    ("codex", "Codex log", load_codex_archive),
    ("claude", "Claude log", load_claude_archive),
    ("opencode", "OpenCode database", load_opencode_archive),
    ("antigravity", "Antigravity summaries", load_antigravity_archive),
]


def load_archives() -> dict[str, Any]:
    items: list[dict[str, Any]] = []
    sources: list[dict[str, Any]] = []
    for source_id, name, loader in ARCHIVE_LOADERS:
        src_items, err = loader()
        items.extend(src_items)
        sources.append(
            {
                "id": source_id,
                "name": name,
                "ok": not err,
                "count": len(src_items),
                "error": err,
            }
        )
    items.sort(key=lambda item: item.get("updatedAt") or 0, reverse=True)
    return {"items": items, "sources": sources}


def get_archives(force: bool = False) -> dict[str, Any]:
    return CACHE.get("archive:sessions", 25.0, load_archives, force)


# ---------------------------------------------------------------------------
# Orca sessions (live + saved)
# ---------------------------------------------------------------------------


def load_live_agents() -> tuple[list[dict[str, Any]], str | None]:
    try:
        result = runtime_rpc("agent.list", timeout=5.0)
        rows = []
        for row in result.get("agents") or []:
            if isinstance(row, dict) and row.get("orcaSessionId"):
                rows.append(row)
        return rows, None
    except Exception as exc:
        return [], error_text(exc)


def orca_session_records() -> tuple[dict[str, dict[str, Any]], list[str]]:
    records: dict[str, dict[str, Any]] = {}
    tabs: list[str] = []
    if not ORCA_SESSION_DB.exists():
        return records, tabs
    try:
        con = sqlite_ro(ORCA_SESSION_DB, timeout=2.5)
        try:
            for row in con.execute("select session_id, record_json from agent_session_records"):
                try:
                    rec = json.loads(row["record_json"])
                except Exception:
                    continue
                if isinstance(rec, dict):
                    records[str(row["session_id"])] = rec
            try:
                tabs = [str(r["session_id"]) for r in con.execute("select session_id from agent_session_tabs order by position")]
            except Exception:
                tabs = []
        finally:
            con.close()
    except Exception:
        pass
    return records, tabs


def workspace_from_record(rec: dict[str, Any]) -> str:
    location = rec.get("location") if isinstance(rec.get("location"), dict) else {}
    workspace_id = str(location.get("workspaceId") or "")
    if "::" in workspace_id:
        return path_label(workspace_id.split("::", 1)[1])
    return path_label(workspace_id)


def session_agents_used(rec: dict[str, Any], extra: list[str], current: str) -> list[str]:
    agents: list[str] = []
    divider = rec.get("providerSwitchDivider")
    if isinstance(divider, dict):
        for key in ("fromAgent", "toAgent"):
            value = divider.get(key)
            if isinstance(value, str) and value and value not in agents:
                agents.append(value)
    for value in extra:
        if isinstance(value, str) and value and value not in agents:
            agents.append(value)
    if current and current not in agents:
        agents.append(current)
    return agents


def live_row_title(row: dict[str, Any], rec: dict[str, Any]) -> str:
    title = row.get("title") if isinstance(row.get("title"), str) else ""
    if not title.strip():
        title = rec.get("conversationName") if isinstance(rec.get("conversationName"), str) else ""
    if not title.strip():
        pct = rec.get("providerConversationTitle")
        if isinstance(pct, dict) and isinstance(pct.get("title"), str):
            title = pct["title"]
    if not title.strip():
        last_turn = rec.get("lastTurn") if isinstance(rec.get("lastTurn"), dict) else {}
        if isinstance(last_turn.get("prompt"), str):
            title = last_turn["prompt"]
    return clean_text(title, 110) or "New chat"


def orca_session_item(sid: str, row: dict[str, Any] | None, rec: dict[str, Any] | None) -> dict[str, Any]:
    row = row or {}
    rec = rec or {}
    last_turn = rec.get("lastTurn") if isinstance(rec.get("lastTurn"), dict) else {}
    agent = str(row.get("agent") or rec.get("provider") or "codex")
    updated = row.get("updatedAt") or rec.get("updatedAt") or rec.get("createdAt") or 0
    if isinstance(last_turn.get("at"), (int, float)):
        updated = max(int(updated or 0), int(last_turn["at"]))
    listed = bool(row)
    state = str(row.get("state") or "")
    if not state:
        state = "idle" if not rec.get("lastTurn") else "done"
    last_message = row.get("lastAssistantMessage") or last_turn.get("reply") or ""
    workspace = row.get("workspace") or row.get("repo") or workspace_from_record(rec)
    return {
        "id": "orca:" + sid,
        "sessionId": sid,
        "source": "orca",
        "agent": agent,
        "agentsUsed": session_agents_used(rec, [], agent),
        "live": True,
        "readOnly": False,
        "inOrcaList": listed,
        "title": live_row_title(row, rec),
        "updatedAt": int(updated or 0),
        "workspace": workspace or "~",
        "state": state,
        "lastMessage": clean_text(last_message, 180),
    }


def load_orca_sessions() -> tuple[list[dict[str, Any]], str | None]:
    live_rows, live_error = load_live_agents()
    live_map = {str(row["orcaSessionId"]): row for row in live_rows}
    records, tabs = orca_session_records()
    ids: list[str] = []
    for sid in list(live_map.keys()) + [t for t in tabs if t in records]:
        if sid not in ids:
            ids.append(sid)
    for sid, rec in records.items():
        if sid in ids:
            continue
        last_turn = rec.get("lastTurn") if isinstance(rec.get("lastTurn"), dict) else {}
        if rec.get("conversationName") or (isinstance(rec.get("providerConversationTitle"), dict) and rec["providerConversationTitle"].get("title")) or last_turn.get("prompt") or last_turn.get("reply"):
            ids.append(sid)
    items = []
    for sid in ids:
        try:
            items.append(orca_session_item(sid, live_map.get(sid), records.get(sid)))
        except Exception:
            continue
    items.sort(key=lambda item: (0 if item.get("state") == "working" else 1, -(item.get("updatedAt") or 0)))
    return items, live_error


def get_sessions(force: bool = False) -> dict[str, Any]:
    orca_items, orca_error = load_orca_sessions()
    archives = get_archives(force)
    orca_ok = orca_error is None and not _status_says_down()
    sources = [
        {
            "id": "orca",
            "name": "Live Orca sessions",
            "ok": orca_ok,
            "count": len(orca_items),
            "error": orca_error if not orca_ok else None,
        },
        *archives.get("sources", []),
    ]
    return {
        "generatedAt": now_ms(),
        "items": orca_items + archives.get("items", []),
        "orcaError": orca_error,
        "sources": sources,
    }


def _status_says_down() -> bool:
    """If the runtime connection file is missing, Orca is closed."""
    return not ORCA_RUNTIME.exists()


def parse_orca_history(page: dict[str, Any]) -> list[dict[str, Any]]:
    items: list[dict[str, Any]] = []
    for entry in page.get("items") or []:
        if not isinstance(entry, dict):
            continue
        body = entry.get("body") if isinstance(entry.get("body"), dict) else {}
        kind = body.get("kind")
        observed = entry.get("observedAt")
        if kind == "message":
            role = body.get("role")
            if role not in ("user", "assistant"):
                continue
            texts: list[str] = []
            for block in body.get("blocks") or []:
                if isinstance(block, dict) and block.get("type") == "text":
                    value = block.get("text")
                    if isinstance(value, str) and value.strip():
                        texts.append(value)
            text = "\n\n".join(texts).strip()
            if not text:
                continue
            items.append({"type": "message", "role": role, "text": text, "at": observed})
        elif kind == "status":
            text = body.get("text") if isinstance(body.get("text"), str) else ""
            switch = body.get("harnessSwitch") if isinstance(body.get("harnessSwitch"), dict) else None
            if switch:
                items.append(
                    {
                        "type": "switch",
                        "text": text or "Switched to another agent",
                        "from": switch.get("fromAgent"),
                        "to": switch.get("toAgent"),
                        "at": observed,
                    }
                )
            elif text:
                items.append({"type": "note", "text": text, "at": observed})
        elif kind in ("error", "notice"):
            text = body.get("text") or body.get("message") or ""
            if isinstance(text, str) and text.strip():
                items.append(
                    {
                        "type": "note",
                        "tone": "error" if kind == "error" else "",
                        "text": ("Error: " if kind == "error" else "") + text.strip(),
                        "at": observed,
                    }
                )
    return items


def parse_orca_id(raw: str) -> str:
    text = str(raw or "").strip()
    if not text.startswith("orca:"):
        raise ValueError("This isn't a live Orca session.")
    sid = text[5:].strip()
    if not re.match(r"^[0-9a-fA-F-]{36}$", sid):
        raise ValueError("Invalid session ID.")
    return sid


def build_orca_detail(session_id: str) -> dict[str, Any]:
    live_rows, live_error = load_live_agents()
    row = next((r for r in live_rows if str(r.get("orcaSessionId")) == session_id), None)
    records, tabs = orca_session_records()
    rec = records.get(session_id) or {}
    if live_error and not rec and session_id not in tabs:
        raise RuntimeError(live_error)
    try:
        page = runtime_rpc(
            "agentSession.history",
            {"sessionId": session_id, "direction": "tail", "limit": 150},
            timeout=8.0,
        )
    except Exception as exc:
        if not row and not rec:
            raise LookupError("This chat doesn't exist in Orca.")
        raise RuntimeError(error_text(exc))
    page = page.get("page") if isinstance(page.get("page"), dict) else {}
    items = parse_orca_history(page)
    options: dict[str, Any] = {}
    try:
        options = runtime_rpc("agentSession.options", {"sessionId": session_id}, timeout=8.0)
    except Exception:
        options = {}

    working = bool(page.get("working"))
    latest_turn = page.get("latestTurn") if isinstance(page.get("latestTurn"), dict) else {}
    turn_state = str(latest_turn.get("state") or "")
    if working:
        state = "working"
    elif turn_state in ("failed", "error"):
        state = "error"
    else:
        state = str((row or {}).get("state") or ("idle" if not items and not rec.get("lastTurn") else "done"))
        if state == "done" and not items and not rec.get("lastTurn"):
            state = "idle"

    agent = str((row or {}).get("agent") or rec.get("provider") or "codex")
    switch_agents: list[str] = []
    for item in items:
        if item.get("type") == "switch":
            switch_agents.append(str(item.get("from") or ""))
            switch_agents.append(str(item.get("to") or ""))
    agents_used = session_agents_used(rec, switch_agents, agent)

    title = live_row_title(row or {}, rec)
    if title == "New chat":
        first_user = next((str(it["text"]) for it in items if it.get("role") == "user"), "")
        if first_user:
            title = clean_text(first_user, 90)

    updated = (row or {}).get("updatedAt") or rec.get("updatedAt") or rec.get("createdAt") or 0
    if isinstance(rec.get("lastTurn"), dict) and isinstance(rec["lastTurn"].get("at"), (int, float)):
        updated = max(int(updated or 0), int(rec["lastTurn"]["at"]))
    if items and isinstance(items[-1].get("at"), (int, float)):
        updated = max(int(updated or 0), int(items[-1]["at"]))

    workspace = (row or {}).get("workspace") or (row or {}).get("repo") or workspace_from_record(rec) or "~"

    context_usage = None
    try:
        usage = ((options.get("contextUsage") or {}).get("current") or {}).get("used") or {}
        used_tokens = usage.get("usedTokens")
        window_tokens = usage.get("windowTokens")
        if isinstance(used_tokens, (int, float)) and isinstance(window_tokens, (int, float)) and window_tokens > 0:
            pct = usage.get("percentage")
            if not isinstance(pct, (int, float)):
                pct = round(100.0 * used_tokens / window_tokens)
            context_usage = {
                "usedTokens": int(used_tokens),
                "windowTokens": int(window_tokens),
                "percentage": float(pct),
            }
    except Exception:
        context_usage = None

    pending = False
    if isinstance(latest_turn.get("state"), str) and latest_turn.get("state") in ("pending", "running"):
        pending = True

    return {
        "id": "orca:" + session_id,
        "sessionId": session_id,
        "source": "orca",
        "agent": agent,
        "agentsUsed": agents_used,
        "live": True,
        "readOnly": False,
        "title": title,
        "updatedAt": int(updated or 0),
        "workspace": workspace,
        "state": state,
        "working": working,
        "pendingTurn": pending,
        "lastMessage": clean_text((row or {}).get("lastAssistantMessage") or "", 180),
        "items": items,
        "contextUsage": context_usage,
        "queued": len(page.get("queuedMessages") or []) if isinstance(page.get("queuedMessages"), list) else 0,
        "permissionMode": ((options.get("current") or {}).get("permissionMode") if isinstance(options.get("current"), dict) else None),
    }


# ---------------------------------------------------------------------------
# Archive: reading saved chats (read-only)
# ---------------------------------------------------------------------------


def claude_message_text(content: Any) -> str:
    if isinstance(content, str):
        return content
    if isinstance(content, list):
        parts: list[str] = []
        for block in content:
            if isinstance(block, dict) and block.get("type") == "text":
                text = block.get("text")
                if isinstance(text, str) and text.strip():
                    parts.append(text)
        return "\n".join(parts)
    return ""


def limit_transcript(items: list[dict[str, Any]], max_items: int = 360, head_keep: int = 30) -> tuple[list[dict[str, Any]], bool]:
    if len(items) <= max_items:
        return items, False
    hidden = len(items) - max_items
    return (
        items[:head_keep]
        + [{"type": "divider", "text": f"… {hidden} messages in the middle are not shown …"}]
        + items[-(max_items - head_keep):],
        True,
    )


def codex_transcript(path: Path) -> dict[str, Any]:
    size = path.stat().st_size
    truncated = False
    if size <= 8_000_000:
        chunks: list[list[str] | None] = [read_head_lines(path, 12_000_000)]
    else:
        truncated = True
        chunks = [read_head_lines(path, 1_200_000), None, read_tail_lines(path, 4_000_000)]
    items: list[dict[str, Any]] = []
    for chunk in chunks:
        if chunk is None:
            items.append({"type": "divider", "text": "… an older part of the chat is not shown (the chat file is large) …"})
            continue
        for obj in iter_json_lines(chunk):
            if obj.get("type") != "response_item":
                continue
            payload = obj.get("payload") if isinstance(obj.get("payload"), dict) else {}
            if payload.get("type") != "message":
                continue
            role = payload.get("role")
            if role not in ("user", "assistant"):
                continue
            text = content_text(payload.get("content")).strip()
            if not text:
                continue
            if role == "user" and not is_real_prompt(text):
                continue
            if role == "assistant" and text.strip() == "No response requested.":
                continue
            items.append({"type": "message", "role": role, "text": text})
    items, capped = limit_transcript(items)
    return {
        "items": items,
        "truncated": truncated or capped,
        "note": "Read-only archive from the Codex file saved on this computer" + (" (the file is large, so the archive shows the first and last messages)." if truncated or capped else "."),
    }


def claude_transcript(path: Path) -> dict[str, Any]:
    size = path.stat().st_size
    truncated = False
    if size <= 8_000_000:
        chunks: list[list[str] | None] = [read_head_lines(path, 12_000_000)]
    else:
        truncated = True
        chunks = [read_head_lines(path, 1_000_000), None, read_tail_lines(path, 2_500_000)]
    items: list[dict[str, Any]] = []
    for chunk in chunks:
        if chunk is None:
            items.append({"type": "divider", "text": "… an older part of the chat is not shown (the chat file is large) …"})
            continue
        for obj in iter_json_lines(chunk):
            obj_type = obj.get("type")
            if obj_type not in ("user", "assistant"):
                continue
            if obj.get("isMeta") or obj.get("isSidechain"):
                continue
            if obj_type == "user" and obj.get("toolUseResult") is not None:
                continue
            message = obj.get("message") if isinstance(obj.get("message"), dict) else {}
            text = claude_message_text(message.get("content")).strip()
            if not text:
                continue
            if obj_type == "user" and not is_real_prompt(text):
                continue
            if obj_type == "assistant" and text.strip() == "No response requested.":
                continue
            items.append({"type": "message", "role": obj_type, "text": text})
    items, capped = limit_transcript(items)
    return {
        "items": items,
        "truncated": truncated or capped,
        "note": "Read-only archive from the Claude file saved on this computer" + (" (the file is large, so the archive shows the first and last messages)." if truncated or capped else "."),
    }


def opencode_user_text(text: str) -> str:
    if text.startswith("[Conversation context carried over"):
        idx = text.rfind("Respond to the user")
        if idx != -1:
            end = text.find("]", idx)
            if end != -1:
                return text[end + 1 :].lstrip("\n ")
        marker = text.find("\n\n[user] ")
        if marker != -1:
            tail = text[marker + len("\n\n[user] ") :]
            return tail.split("\n\n[assistant]")[0].strip()
        return ""
    return text


def opencode_transcript(session_id: str) -> dict[str, Any]:
    if not re.match(r"^[A-Za-z0-9_\-]+$", session_id):
        raise ValueError("Invalid OpenCode session ID.")
    con = sqlite_ro(OPENCODE_DB, timeout=3.0)
    try:
        total = con.execute(
            "select count(*) from session_message where session_id = ? and type in ('user','assistant')",
            (session_id,),
        ).fetchone()[0]
        max_rows = 200
        truncated = total > max_rows
        rows = con.execute(
            """
            select id, type, seq, time_created, data from (
                select id, type, seq, time_created, data
                from session_message
                where session_id = ? and type in ('user','assistant')
                order by seq desc
                limit ?
            ) order by seq asc
            """,
            (session_id, max_rows),
        ).fetchall()
        items: list[dict[str, Any]] = []
        for row in rows:
            try:
                data = json.loads(row["data"])
            except Exception:
                continue
            if not isinstance(data, dict):
                continue
            if row["type"] == "user":
                meta = data.get("metadata") if isinstance(data.get("metadata"), dict) else {}
                text = meta.get("displayText") or data.get("text") or ""
                if not isinstance(text, str):
                    continue
                text = opencode_user_text(text.strip()).strip()
                if not text:
                    continue
                items.append({"type": "message", "role": "user", "text": text})
            else:
                parts = con.execute(
                    "select data from session_part where message_id = ? and type = 'text' order by ordinal asc",
                    (row["id"],),
                ).fetchall()
                texts: list[str] = []
                for part in parts:
                    try:
                        pd = json.loads(part["data"])
                    except Exception:
                        continue
                    if isinstance(pd, dict) and isinstance(pd.get("text"), str) and pd["text"].strip():
                        texts.append(pd["text"])
                text = "\n\n".join(texts).strip()
                if not text or text == "No response requested.":
                    continue
                items.append({"type": "message", "role": "assistant", "text": text})
    finally:
        con.close()
    items, capped = limit_transcript(items)
    truncated = truncated or capped
    return {
        "items": items,
        "truncated": truncated,
        "note": "Read-only archive from the OpenCode database saved on this computer" + (" (showing the latest messages)." if truncated else "."),
    }


def resolve_under(base: Path, rel: str, suffix: str = "") -> Path:
    rel = rel.replace("\\", "/").strip()
    if not rel or rel.startswith("/") or ".." in rel.split("/"):
        raise LookupError("Invalid chat path.")
    candidate = (base / rel)
    if suffix and not candidate.name.endswith(suffix):
        candidate = Path(str(candidate) + suffix)
    base_resolved = base.resolve()
    resolved = candidate.resolve()
    try:
        resolved.relative_to(base_resolved)
    except ValueError:
        raise LookupError("Invalid chat path.")
    if not resolved.is_file():
        raise LookupError("Chat file not found.")
    return resolved


def find_archive_item(raw_id: str) -> dict[str, Any] | None:
    for item in get_archives(False).get("items", []):
        if item.get("id") == raw_id:
            return item
    return None


def build_archive_detail(raw_id: str) -> dict[str, Any]:
    if ":" not in raw_id:
        raise LookupError("Chat not found.")
    source, rest = raw_id.split(":", 1)
    if source not in ALLOWED_ARCHIVE_SOURCES:
        raise LookupError("Chat not found.")
    item = find_archive_item(raw_id)
    now = now_ms()
    if source == "codex":
        path = resolve_under(CODEX_DIR, rest, ".jsonl")
        meta = item or codex_chat(path)
        transcript = codex_transcript(path)
    elif source == "claude":
        path = resolve_under(CLAUDE_DIR, rest, ".jsonl")
        meta = item or claude_chat(path)
        transcript = claude_transcript(path)
    elif source == "opencode":
        if not item:
            # The session may be newer than the cache; fetch it directly
            con = sqlite_ro(OPENCODE_DB, timeout=3.0)
            try:
                row = con.execute(
                    "select id, title, time_updated, directory, model from session_v2 where id = ?",
                    (rest,),
                ).fetchone()
            finally:
                con.close()
            if not row:
                raise LookupError("Chat not found.")
            item = {
                "id": "opencode:" + str(row["id"]),
                "source": "opencode",
                "agent": "opencode",
                "title": opencode_title(row["title"]),
                "updatedAt": int(row["time_updated"] or 0),
                "workspace": path_label(row["directory"]),
                "model": opencode_model(row["model"]),
                "lastMessage": "",
            }
        meta = item
        transcript = opencode_transcript(rest)
    else:  # antigravity
        meta = item
        if not meta:
            raise LookupError("Chat not found.")
        steps = meta.get("stepCount")
        transcript = {
            "items": [],
            "truncated": False,
            "note": "Antigravity doesn't save the chat text in its summaries database, so only the title and stats are available here"
            + (f" ({steps} steps)." if steps else "."),
        }
    session = dict(meta)
    session.update(
        {
            "id": raw_id,
            "source": source,
            "live": False,
            "readOnly": True,
            "truncated": bool(transcript.get("truncated")),
            "note": transcript.get("note") or "",
            "items": transcript.get("items") or [],
        }
    )
    if not session.get("updatedAt"):
        session["updatedAt"] = now
    return session


# ---------------------------------------------------------------------------
# Control: new chat / send / switch agent / open in Orca
# ---------------------------------------------------------------------------


def require_agent(agent: str, accounts: dict[str, Any]) -> dict[str, Any]:
    installed = get_installed(False)
    allowed = {str(a["id"]): a for a in installed.get("agents") or [] if isinstance(a, dict) and a.get("id")}
    if agent not in allowed:
        raise ValueError("The selected agent isn't available on this computer.")
    available, note = agent_availability(agent, accounts)
    if not available:
        raise ValueError(f"{agent_name(agent)} isn't ready: {note}")
    return allowed[agent]


def api_launch_session(body: dict[str, Any]) -> dict[str, Any]:
    agent = str(body.get("agent") or "codex").strip()
    prompt = str(body.get("prompt") or "").strip()
    if not prompt:
        raise ValueError("Write a first message to start the chat.")
    if len(prompt) > MAX_TEXT:
        raise ValueError(f"The message is too long (limit {MAX_TEXT} characters).")
    status = get_status(False)
    if not status.get("running"):
        raise RuntimeError("Orca is not running. Start it first, then start a chat.")
    require_agent(agent, get_accounts(False))
    args = [
        "agent",
        "launch",
        "--agent",
        agent,
        "--worktree",
        f"path:{HOME}",
        "--surface",
        "chat",
        "--prompt",
        prompt,
        "--json",
    ]
    model = body.get("model")
    if isinstance(model, str) and model.strip():
        args[-1:-1] = ["--model", model.strip()]
    result = cli_result(run_orca_json(args, timeout=30.0))
    outcome = result.get("outcome") if isinstance(result.get("outcome"), dict) else {}
    session_id = outcome.get("sessionId")
    if not session_id:
        detail = ""
        receipt = result.get("receipt") if isinstance(result.get("receipt"), dict) else {}
        if receipt.get("detail"):
            detail = " — " + clean_text(str(receipt.get("detail")), 160)
        raise RuntimeError("Orca didn't open the new chat correctly" + detail)
    if not re.match(r"^[0-9a-fA-F-]{36}$", str(session_id)):
        raise RuntimeError("Orca returned an unexpected session ID.")
    return {
        "ok": True,
        "id": "orca:" + str(session_id),
        "sessionId": str(session_id),
        "agent": agent,
        "worktreeId": result.get("worktreeId"),
        "outcomeKind": outcome.get("kind"),
    }


def api_send_message(body: dict[str, Any]) -> dict[str, Any]:
    session_id = parse_orca_id(str(body.get("id") or ""))
    text = str(body.get("text") or "").strip()
    if not text:
        raise ValueError("Write a message first.")
    if len(text) > MAX_TEXT:
        raise ValueError(f"The message is too long (limit {MAX_TEXT} characters).")
    status = get_status(False)
    if not status.get("running"):
        raise RuntimeError("Orca is not running. Start it first to send messages.")
    accounts = get_accounts(False)
    agent = body.get("agent")
    agent = str(agent).strip() if isinstance(agent, str) and agent.strip() else None
    if agent:
        require_agent(agent, accounts)

    live_rows, _ = load_live_agents()
    row = next((r for r in live_rows if str(r.get("orcaSessionId")) == session_id), None)
    records, _tabs = orca_session_records()
    rec = records.get(session_id) or {}
    current_agent = str((row or {}).get("agent") or rec.get("provider") or "codex")

    switched_from = None
    if agent:
        if agent != current_agent:
            switched_from = current_agent
        # Always pin the choice before sending: the same agent cancels any pending switch, another agent switches the session.
        set_target_agent(session_id, agent)

    result = cli_result(
        run_orca_json(
            [
                "agent",
                "send",
                "--id",
                f"orca_session_id:{session_id}",
                "--text",
                text,
                "--json",
            ],
            timeout=25.0,
        )
    )
    receipt = result.get("receipt") if isinstance(result.get("receipt"), dict) else {}
    return {
        "ok": True,
        "id": "orca:" + session_id,
        "sessionId": session_id,
        "agent": agent or current_agent,
        "switchedFrom": switched_from,
        "requestId": receipt.get("requestId"),
        "status": result.get("status"),
    }


def api_reveal_session(body: dict[str, Any]) -> dict[str, Any]:
    session_id = parse_orca_id(str(body.get("id") or ""))
    result = runtime_action("agentSession.reveal", {"sessionId": session_id}, timeout=8.0)
    return {"ok": True, "sessionId": session_id, "readable": bool(result.get("readable", True))}


def api_start_orca() -> dict[str, Any]:
    status = get_status(True)
    if status.get("running"):
        return {"ok": True, "already": True}
    if not ORCA_EXE.exists():
        raise RuntimeError("Orca's launch file wasn't found in its usual location.")
    flags = 0
    if os.name == "nt":
        flags = getattr(subprocess, "DETACHED_PROCESS", 0) | getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
    subprocess.Popen([str(ORCA_EXE)], cwd=str(ORCA_EXE.parent), close_fds=True, creationflags=flags)
    return {"ok": True, "started": True}


# ---------------------------------------------------------------------------
# Combined status
# ---------------------------------------------------------------------------


def build_state(force: bool = False) -> dict[str, Any]:
    with ThreadPoolExecutor(max_workers=6) as pool:
        f_status = pool.submit(get_status, force)
        f_accounts = pool.submit(get_accounts, force)
        f_installed = pool.submit(get_installed, force)
        f_settings = pool.submit(get_settings, force)
        f_archives = pool.submit(get_archives, force)
        status = f_status.result()
        accounts = f_accounts.result()
        installed = f_installed.result()
        settings = f_settings.result()
        archives = f_archives.result()

    limits = build_limits(accounts, bool(status.get("running")))
    agents = []
    for row in installed.get("agents") or []:
        aid = str(row["id"])
        if accounts.get("ok"):
            available, note = agent_availability(aid, accounts)
            _AGENT_AVAIL_GOOD[aid] = (available, note)
        else:
            cached = _AGENT_AVAIL_GOOD.get(aid)
            if cached is not None:
                available, note = cached
                if not available and note:
                    note = note + " (last known status — Orca is not running)"
            else:
                available, note = True, ""
        agents.append(
            {
                "id": aid,
                "name": row.get("name") or agent_name(aid),
                "default": bool(row.get("default")),
                "available": available,
                "note": note,
            }
        )

    settings_data = settings.get("data") if settings.get("ok") and isinstance(settings.get("data"), dict) else {}
    settings_out = {
        "ok": bool(settings.get("ok")),
        "autoContinue": bool(settings_data.get("nativeChatAutoContinueAfterUsageLimit")) if settings.get("ok") else None,
        "keepAwake": bool(settings_data.get("keepComputerAwakeWhileAgentsRun")) if settings.get("ok") else None,
        "defaultSurface": settings_data.get("agentDefaultSurface") if settings.get("ok") else None,
        "error": settings.get("error"),
    }

    sources = []
    if status.get("running"):
        sources.append({"id": "orca", "name": "Orca CLI + Runtime", "ok": True, "detail": f"Connected · version {status.get('version') or '—'}"})
    else:
        sources.append({"id": "orca", "name": "Orca CLI + Runtime", "ok": False, "detail": "Orca is not running"})
    for src in archives.get("sources", []):
        sources.append(
            {
                "id": src["id"],
                "name": src["name"],
                "ok": bool(src.get("ok")),
                "detail": f"{src.get('count', 0)} chats" if src.get("ok") else (src.get("error") or "Couldn't read"),
            }
        )

    return {
        "generatedAt": now_ms(),
        "version": VERSION,
        "orca": status,
        "limits": limits,
        "agents": agents,
        "installedOk": bool(installed.get("ok")),
        "settings": settings_out,
        "sources": sources,
    }


# ---------------------------------------------------------------------------
# HTTP
# ---------------------------------------------------------------------------


STATIC_TYPES = {
    "favicon.ico": "image/x-icon",
    "icon-180.png": "image/png",
    "icon-256.png": "image/png",
    "icon-512.png": "image/png",
    "app.css": "text/css; charset=utf-8",
    "app.js": "application/javascript; charset=utf-8",
}
FONT_NAMES = {"DUBAI-REGULAR.TTF", "DUBAI-MEDIUM.TTF", "DUBAI-BOLD.TTF", "DUBAI-LIGHT.TTF"}


class DashboardHandler(BaseHTTPRequestHandler):
    server_version = f"{APP_NAME}/{VERSION}"
    protocol_version = "HTTP/1.1"

    # ---- helpers ----
    def _send_json(self, payload: dict[str, Any], status: int = 200) -> None:
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def _send_bytes(self, body: bytes, content_type: str, cache: str = "no-store") -> None:
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Cache-Control", cache)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        try:
            self.wfile.write(body)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def _error(self, status: int, message: str) -> None:
        self._send_json({"ok": False, "error": message}, status=status)

    def _read_body(self) -> dict[str, Any]:
        try:
            length = int(self.headers.get("Content-Length") or "0")
        except ValueError:
            raise ValueError("Invalid request length.")
        if length <= 0:
            return {}
        if length > 512 * 1024:
            raise ValueError("Request is too large.")
        raw = self.rfile.read(length)
        try:
            data = json.loads(raw.decode("utf-8"))
        except Exception:
            raise ValueError("Request body isn't valid JSON.")
        if not isinstance(data, dict):
            raise ValueError("Invalid request format.")
        return data

    def _check_origin(self) -> bool:
        origin = self.headers.get("Origin")
        if not origin:
            return True
        host = self.headers.get("Host") or ""
        return urlparse(origin).netloc == host

    # ---- GET ----
    def do_GET(self) -> None:  # noqa: N802
        parsed = urlparse(self.path)
        path = parsed.path
        query = parse_qs(parsed.query or "")
        force = query.get("force", ["0"])[0] in ("1", "true", "yes")

        if path == "/api/health":
            self._send_json({"app": APP_NAME, "ok": True, "version": VERSION})
            return
        if path == "/api/state":
            with _API_LOCK:
                try:
                    payload = build_state(force=force)
                    payload["ok"] = True
                    self._send_json(payload)
                except Exception as exc:
                    log_line(f"state error: {error_text(exc)}")
                    self._error(500, error_text(exc))
            return
        if path == "/api/sessions":
            with _API_LOCK:
                try:
                    payload = get_sessions(force=force)
                    payload["ok"] = True
                    self._send_json(payload)
                except Exception as exc:
                    log_line(f"sessions error: {error_text(exc)}")
                    self._error(500, error_text(exc))
            return
        if path == "/api/session":
            raw_id = (query.get("id") or [""])[0]
            if not raw_id:
                self._error(400, "No chat ID.")
                return
            try:
                if raw_id.startswith("orca:"):
                    session = build_orca_detail(parse_orca_id(raw_id))
                else:
                    session = build_archive_detail(raw_id)
                self._send_json({"ok": True, "session": session, "generatedAt": now_ms()})
            except ValueError as exc:
                self._error(400, error_text(exc))
            except LookupError as exc:
                self._error(404, error_text(exc))
            except Exception as exc:
                log_line(f"session error [{raw_id}]: {error_text(exc)}")
                self._error(503, error_text(exc))
            return
        if path in ("/", "/index.html"):
            index = STATIC_DIR / "index.html"
            if not index.exists():
                self._error(500, "Interface file not found.")
                return
            self._send_bytes(index.read_bytes(), "text/html; charset=utf-8")
            return
        if path == "/favicon.ico":
            icon = STATIC_DIR / "favicon.ico"
            if icon.exists():
                self._send_bytes(icon.read_bytes(), "image/x-icon", "public, max-age=3600")
            else:
                self.send_response(204)
                self.send_header("Content-Length", "0")
                self.end_headers()
            return
        if path.startswith("/static/"):
            name = path[len("/static/") :]
            if name in STATIC_TYPES:
                target = STATIC_DIR / name
                if target.is_file():
                    cache = "no-store" if name in ("app.js", "app.css") else "public, max-age=3600"
                    self._send_bytes(target.read_bytes(), STATIC_TYPES[name], cache)
                    return
            if name.startswith("fonts/"):
                font_name = name[len("fonts/") :]
                if font_name in FONT_NAMES:
                    target = STATIC_DIR / "fonts" / font_name
                    if target.is_file():
                        self._send_bytes(target.read_bytes(), "font/ttf", "public, max-age=604800")
                        return
            self._error(404, "File not found.")
            return
        self._error(404, "Page not found.")

    # ---- POST ----
    def do_POST(self) -> None:  # noqa: N802
        parsed = urlparse(self.path)
        path = parsed.path
        if not self._check_origin():
            self._error(403, "Request didn't come from the local interface.")
            return

        if path == "/api/heartbeat":
            global LAST_HEARTBEAT
            with _HEARTBEAT_LOCK:
                LAST_HEARTBEAT = time.monotonic()
            self._send_json({"ok": True})
            return
        if path == "/api/bye":
            global BYE_AT
            with _HEARTBEAT_LOCK:
                BYE_AT = time.monotonic()
            self._send_json({"ok": True})
            return

        try:
            body = self._read_body()
        except ValueError as exc:
            self._error(400, error_text(exc))
            return

        try:
            if path == "/api/sessions/new":
                self._send_json(api_launch_session(body))
                return
            if path == "/api/sessions/send":
                self._send_json(api_send_message(body))
                return
            if path == "/api/orca/reveal":
                self._send_json(api_reveal_session(body))
                return
            if path == "/api/orca/start":
                self._send_json(api_start_orca())
                return
            self._error(404, "Page not found.")
        except ValueError as exc:
            self._error(400, error_text(exc))
        except LookupError as exc:
            self._error(404, error_text(exc))
        except RuntimeError as exc:
            log_line(f"POST {path} runtime error: {error_text(exc)}")
            self._error(503, error_text(exc))
        except Exception as exc:
            log_line(f"POST {path} error: {exc!r}")
            self._error(500, error_text(exc))

    def log_message(self, fmt: str, *args: Any) -> None:
        return


_API_LOCK = threading.Lock()


# ---------------------------------------------------------------------------
# App launch: server + standalone window
# ---------------------------------------------------------------------------


def dashboard_running(port: int) -> bool:
    try:
        with urllib.request.urlopen(f"http://{HOST}:{port}/api/health", timeout=0.6) as response:
            data = json.loads(response.read().decode("utf-8", errors="replace"))
            return data.get("app") == APP_NAME and data.get("ok") is True
    except Exception:
        return False


def choose_server(preferred: int) -> tuple[ThreadingHTTPServer | None, int, bool]:
    for port in range(preferred, preferred + 10):
        if dashboard_running(port):
            return None, port, True
        try:
            server = ThreadingHTTPServer((HOST, port), DashboardHandler)
            server.daemon_threads = True
            return server, port, False
        except OSError:
            continue
    raise RuntimeError("No free port in the 8790–8799 range.")


def find_app_browser() -> Path | None:
    candidates = [
        Path(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
        Path(r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"),
        Path(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
        Path(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
    ]
    for candidate in candidates:
        if candidate.exists():
            return candidate
    return None


def open_app_window(url: str) -> bool:
    exe = find_app_browser()
    if not exe:
        return False
    profile = Path(os.environ.get("LOCALAPPDATA") or str(HOME)) / "OrcaDashboard" / "app-profile"
    try:
        profile.mkdir(parents=True, exist_ok=True)
    except OSError:
        pass
    args = [
        str(exe),
        f"--app={url}",
        f"--user-data-dir={profile}",
        "--window-size=1380,900",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-sync",
        "--hide-crash-restore-bubble",
    ]
    flags = 0
    if os.name == "nt":
        flags = getattr(subprocess, "DETACHED_PROCESS", 0) | getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
    try:
        subprocess.Popen(args, close_fds=True, creationflags=flags)
        return True
    except Exception as exc:
        log_line(f"open_app_window failed: {exc!r}")
        return False


def heartbeat_watchdog(server: ThreadingHTTPServer, started: float) -> None:
    while True:
        time.sleep(1.0)
        now = time.monotonic()
        with _HEARTBEAT_LOCK:
            hb = LAST_HEARTBEAT
            bye = BYE_AT
        if bye and now - bye > 4.0 and hb < bye:
            log_line("window closed (bye without heartbeat); stopping server")
            server.shutdown()
            return
        if hb and now - hb > 180.0:
            log_line("heartbeat lost for 180s; stopping server")
            server.shutdown()
            return
        if not hb and now - started > 120.0:
            log_line("no window ever connected; stopping server")
            server.shutdown()
            return


def main() -> int:
    parser = argparse.ArgumentParser(description="Orca Control")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT)
    parser.add_argument("--no-open", action="store_true", help="Don't open any window")
    parser.add_argument(
        "--open-app",
        "--open-window",
        dest="open_app",
        action="store_true",
        help="Open a standalone app window and stop the server when it closes",
    )
    args = parser.parse_args()

    try:
        server, port, already = choose_server(args.port)
    except Exception as exc:
        log_line(f"choose_server failed: {exc}")
        return 1

    url = f"http://{HOST}:{port}/"
    if already:
        if not args.no_open:
            if args.open_app and open_app_window(url):
                pass
            else:
                webbrowser.open(url)
        return 0

    assert server is not None
    app_mode = bool(args.open_app)
    started = time.monotonic()

    def open_later() -> None:
        if args.no_open:
            return
        if app_mode and open_app_window(url):
            return
        try:
            webbrowser.open(url)
        except Exception:
            pass

    if app_mode:
        threading.Thread(target=heartbeat_watchdog, args=(server, started), daemon=True).start()

    threading.Thread(target=open_later, daemon=True).start()
    try:
        server.serve_forever(poll_interval=0.4)
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
