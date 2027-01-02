'use strict';

/* Shared state, texts, small helpers. Everything else builds on this file. */

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {});
const $ = (sel, root) => (root || document).querySelector(sel);
const $$ = (sel, root) => Array.from((root || document).querySelectorAll(sel));
const esc = (s) => window.MD.esc(s);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const svg = (body, size, extra) =>
  `<svg class="ic" width="${size || 16}" height="${size || 16}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"${extra || ''}>${body}</svg>`;

const IC = {
  sun: svg('<circle cx="12" cy="12" r="4.2"/><path d="M12 2.5v2M12 19.5v2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M2.5 12h2M19.5 12h2M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4"/>'),
  moon: svg('<path d="M20 14.2A8.2 8.2 0 1 1 9.8 4a6.6 6.6 0 0 0 10.2 10.2z"/>'),
  up: svg('<path d="M12 19V5M5.5 11.5L12 5l6.5 6.5"/>', 17),
  stop: svg('<rect x="6.5" y="6.5" width="11" height="11" rx="2" fill="currentColor" stroke="none"/>'),
  ext: svg('<path d="M14 4h6v6M20 4l-9 9M18 14v4a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4"/>', 15),
  plus: svg('<path d="M12 5v14M5 12h14"/>'),
  folder: svg('<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>', 15),
  trash: svg('<path d="M4 7h16M9 7V4.5h6V7M6.5 7l.8 12.5h9.4L17.5 7"/>', 15),
  gear: svg('<path d="M4 7.5h8M17 7.5h3M4 16.5h3M12 16.5h8"/><circle cx="14.5" cy="7.5" r="2.3"/><circle cx="9.5" cy="16.5" r="2.3"/>'),
  refresh: svg('<path d="M19.5 11a7.6 7.6 0 0 0-13.7-3.8M5 4v4h4M4.5 13a7.6 7.6 0 0 0 13.7 3.8M19 20v-4h-4"/>', 15),
  play: svg('<path d="M8 5.5v13l10.5-6.5z"/>', 15),
  mic: svg('<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21"/>'),
  repeat: svg('<path d="M17 3l3.5 3.5L17 10M3.5 11.5V10A3.5 3.5 0 0 1 7 6.5h13.5M7 21l-3.5-3.5L7 14M20.5 12.5V14a3.5 3.5 0 0 1-3.5 3.5H3.5"/>', 15),
  x: svg('<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>', 14),
  check: svg('<path d="M5 12.5l4.5 4.5L19 7.5"/>', 14),
  search: svg('<circle cx="11" cy="11" r="6.5"/><path d="M20 20l-4.2-4.2"/>', 15),
  down: svg('<path d="M6 9.5l6 6 6-6"/>', 14),
  chev: svg('<path d="M9 6l6 6-6 6"/>', 13),
  copy: svg('<rect x="8.5" y="8.5" width="11" height="11" rx="2"/><path d="M15.5 8.5v-2a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2"/>', 14),
  more: svg('<circle cx="5.5" cy="12" r="1.2" fill="currentColor"/><circle cx="12" cy="12" r="1.2" fill="currentColor"/><circle cx="18.5" cy="12" r="1.2" fill="currentColor"/>'),
  phone: svg('<rect x="7" y="2.5" width="10" height="19" rx="2.3"/><path d="M11 18.2h2"/>', 15),
  clip: svg('<path d="M21.4 11.1l-9.2 9.2a6 6 0 0 1-8.5-8.5l9.2-9.2a4 4 0 0 1 5.6 5.6l-9.2 9.2a2 2 0 0 1-2.8-2.8l8.5-8.5"/>', 15),
  quote: svg('<path d="M9 10H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h3a2 2 0 0 1 2 2v5a5 5 0 0 1-5 5M21 10h-4a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h3a2 2 0 0 1 2 2v5a5 5 0 0 1-5 5"/>', 14),
  files: svg('<path d="M14 2.5H7a2 2 0 0 0-2 2v15a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V7.5z"/><path d="M14 2.5v5h5M9 13h6M9 17h4"/>', 15),
  branch: svg('<circle cx="6" cy="6" r="2.5"/><circle cx="6" cy="18" r="2.5"/><circle cx="18" cy="10" r="2.5"/><path d="M6 8.5v7M8.5 6H13a5 5 0 0 1 5 1.5"/>', 14),
  list: svg('<path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01"/>', 15),
  prev: svg('<path d="M6 14.5l6-6 6 6"/>', 14),
  pin: svg('<path d="M12 17v5M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>', 14),
  eyeOff: svg('<path d="M17.94 17.94A10.1 10.1 0 0 1 12 20c-7 0-11-8-11-8a18.5 18.5 0 0 1 5.06-5.94M9.9 4.24A9.1 9.1 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19M14.12 14.12a3 3 0 1 1-4.24-4.24M2 2l20 20"/>', 14),
  eye: svg('<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7z"/><circle cx="12" cy="12" r="3"/>', 14),
  folderOpen: svg('<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v1H6.2a2 2 0 0 0-1.9 1.4L3.5 15V7.5z"/><path d="M3.5 15l1.3-4.1A2 2 0 0 1 6.7 9.5h13.5a1.5 1.5 0 0 1 1.4 2l-1.5 5a2 2 0 0 1-1.9 1.5H5.5a2 2 0 0 1-2-2z"/>', 15),
};

/* ---------- Things remembered on this computer ---------- */
const Memo = {
  get(key, fallback) {
    try {
      const raw = localStorage.getItem('orca.' + key);
      return raw == null ? fallback : JSON.parse(raw);
    } catch {
      return fallback;
    }
  },
  set(key, value) {
    try {
      localStorage.setItem('orca.' + key, JSON.stringify(value));
    } catch {
      /* storage full or blocked: only convenience is lost */
    }
  },
};

const S = {
  lang: 'ar',
  theme: 'dark',
  prefs: null,
  homePath: '',
  state: null,
  sessions: null,
  scope: 'all',
  agentFilter: 'all',
  query: '',
  mode: 'new', // 'new' | 'chat'
  currentId: null,
  detail: null,
  detailMisses: 0,
  // Models: agent -> { models, error, fixedModel }
  models: {},
  modelsAt: {},
  modelLoads: {},
  // Home screen
  picked: Memo.get('picked', []), // [{ agent, model, effort, role }]
  roomMode: Memo.get('roomMode', 'team'), // 'team' | 'equal' | 'parallel'
  autoRun: Memo.get('autoRun', false),
  workspace: '',
  workspaces: null,
  starting: false,
  // Single chat: what the next message uses. `touched` = the person changed it by hand.
  sel: { agent: '', model: '', effort: '', touched: false },
  drafts: Memo.get('drafts', {}), // chat ID -> unsent text ('new' = home screen)
  pending: {}, // chat ID -> [{ text, at, seen }] sent, not yet in the transcript
  stopping: new Set(),
  fresh: new Set(Memo.get('fresh', [])), // chats that finished while the person was elsewhere
  hex: { state: 'idle', targetId: null, chatId: null, startedAt: 0, timer: null, level: 0 },
  mobile: null,
  popover: null,
  attachments: {}, // chatKey -> [{ path, name, isImage, sizeBytes, previewUrl }]
  quotes: {}, // chatKey -> { text, author }
  chatSearch: { open: false, query: '', matches: [], index: 0 },
  filesDrawer: { open: false, loading: false, data: null },
  spin: { side: false, limits: false, chat: false },
};

function t(key, ...args) {
  const val = (window.I18N[S.lang] || window.I18N.ar)[key];
  if (typeof val === 'function') return val(...args);
  return val != null ? val : key;
}

function saveDraft(id, text) {
  if (text) S.drafts[id] = text;
  else delete S.drafts[id];
  clearTimeout(saveDraft.timer);
  saveDraft.timer = setTimeout(() => Memo.set('drafts', S.drafts), 300);
}

/* ---------- Messages to the person ---------- */
function toast(msg, isErr) {
  const el = document.createElement('div');
  el.className = 'toast' + (isErr ? ' err' : '');
  el.textContent = msg;
  if (isErr) el.setAttribute('role', 'alert');
  $('#toasts').appendChild(el);
  setTimeout(() => {
    el.classList.add('leaving');
    setTimeout(() => el.remove(), 200);
  }, isErr ? 6500 : 3400);
}

const ERROR_TEXT = {
  ORCA_NOT_RUNNING: 'errOrcaDown',
  'Orca runtime unreachable': 'errOrcaDown',
  ORCA_NOT_INSTALLED: 'errOrcaMissing',
  ORCA_START_FAILED: 'errOrcaStart',
  ORCA_TIMEOUT: 'errOrcaTimeout',
  WORKSPACE_NOT_FOUND: 'errWorkspaceMissing',
  WORKSPACE_REGISTER_FAILED: 'errWorkspaceRegister',
  selector_not_found: 'errWorkspaceRegister',
  EMPTY_PROMPT: 'errEmpty',
  NO_AGENTS_SELECTED: 'errNoAgents',
  CLAUDE_SIGNIN_REQUIRED: 'errClaudeSignin',
  ROOM_BUSY: 'errRoomBusy',
  LAST_MEMBER: 'errLastMember',
  NO_REVIEWERS: 'errNoReviewers',
  NOTHING_TO_REVIEW: 'errNoReviewers',
  MESSAGE_LOST: 'errMessageLost',
  SESSION_LOST: 'errSessionLost',
  TURN_FAILED: 'errTurnFailed',
  identity_required: 'errChatGone',
  recordMissing: 'errChatGone',
  "didn't start": 'errAgentStart',
  'chats need': 'errAgentOld',
  HEX_OFFLINE: 'errHexOffline',
  HEX_LISTENER_OFF: 'errHexListenerOff',
  'dictation-busy': 'errHexBusy',
  HEX_ALREADY_RECORDING: 'errHexBusy',
  'service-capture-busy': 'errHexBusy',
  BACKUP_AGENT_REQUIRED: 'autoNeedBackup',
  CODEX_CLI_MISSING: 'errCodexMissing',
  CODEX_DESKTOP_BUSY: 'errCodexDesktopBusy',
  CODEX_THREAD_LOCKED: 'errCodexLocked',
  CODEX_CHAT_BUSY: 'errCodexBusy',
  CODEX_SESSION_INVALID: 'errCodexGone',
  ATTACHMENT_TOO_LARGE: 'attachTooBig',
  ORCA_PROMPT_DESKTOP_ONLY: 'errPromptDesktopOnly',
};

function friendlyError(err) {
  const msg = String((err && err.message) || err || '').trim();
  const hit = Object.keys(ERROR_TEXT).find((code) => msg.includes(code));
  return hit ? t(ERROR_TEXT[hit]) : msg || t('errTurnFailed');
}

/** Runs a command; on failure says why. Resolves to the result, or `undefined` when it failed. */
async function attempt(run, button) {
  if (button) button.disabled = true;
  try {
    const res = await run();
    return res === undefined || res === null ? true : res;
  } catch (err) {
    toast(friendlyError(err), true);
    return undefined;
  } finally {
    if (button && button.isConnected) button.disabled = false;
  }
}

/** Resolves to true, false, or 'other' for the optional middle button. */
function confirmDialog({ title, body, action, danger, other }) {
  return new Promise((resolve) => {
    const dlg = document.createElement('dialog');
    dlg.className = 'confirm';
    dlg.innerHTML =
      `<h2>${esc(title)}</h2>${body ? `<p>${esc(body)}</p>` : ''}` +
      `<div class="row end"><button class="btn" value="no" type="button">${esc(t('cancel'))}</button>` +
      (other ? `<button class="btn" value="other" type="button">${esc(other)}</button>` : '') +
      `<button class="btn ${danger ? 'danger' : 'primary'}" value="yes" type="button">${esc(action)}</button></div>`;
    document.body.appendChild(dlg);
    const done = (ok) => {
      dlg.close();
      dlg.remove();
      resolve(ok);
    };
    dlg.addEventListener('click', (e) => {
      if (e.target === dlg) done(false);
      else if (e.target.value) done(e.target.value === 'other' ? 'other' : e.target.value === 'yes');
    });
    dlg.addEventListener('cancel', (e) => {
      e.preventDefault();
      done(false);
    });
    dlg.showModal();
    $(other ? 'button[value="other"]' : 'button[value="yes"]', dlg).focus();
  });
}

/* ---------- Time ---------- */
const locale = () => (S.lang === 'ar' ? 'ar-EG-u-nu-latn' : 'en-US');
const fmtDate = (ms, opts) => (ms ? new Intl.DateTimeFormat(locale(), opts).format(new Date(Number(ms))) : '');
const fmtClock = (ms) => fmtDate(ms, { hour: 'numeric', minute: '2-digit' });

function relTime(ms) {
  if (!ms) return '';
  const diff = Date.now() - Number(ms);
  if (diff < 45e3) return t('now');
  if (diff < 36e5) return t('minAgo', Math.max(1, Math.round(diff / 6e4)));
  if (diff < 864e5) return t('hrAgo', Math.round(diff / 36e5));
  return fmtDate(ms, { day: 'numeric', month: 'short' });
}

function dayGroup(ms) {
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  if (ms >= start.getTime()) return 'today';
  if (ms >= start.getTime() - 864e5) return 'yesterday';
  if (ms >= start.getTime() - 6 * 864e5) return 'thisWeek';
  return 'older';
}

function fmtReset(ms) {
  if (!ms) return '';
  const d = new Date(Number(ms));
  const now = new Date();
  const clock = fmtClock(ms);
  let day = fmtDate(ms, { weekday: 'short', day: 'numeric', month: 'short' });
  if (d.toDateString() === now.toDateString()) day = t('today');
  else if (new Date(now.getTime() + 864e5).toDateString() === d.toDateString()) day = t('tomorrow');
  const mins = Math.round((d - now) / 6e4);
  const left = mins > 0 ? ` · ${t('inDur', Math.floor(mins / 1440), Math.floor((mins % 1440) / 60), mins % 60)}` : '';
  return `${day} · ${clock}${left}`;
}

/** When a limit starts over, concise yet clear with date when beyond tomorrow. */
function fmtResetShort(ms) {
  if (!ms || ms < Date.now()) return '';
  const d = new Date(Number(ms));
  const day = d.toDateString();
  const clock = fmtClock(ms);
  if (day === new Date().toDateString()) return clock;
  if (S.lang === 'ar' && day === new Date(Date.now() + 864e5).toDateString()) return `${t('tomorrow')} ${clock}`;
  return `${fmtDate(ms, { weekday: 'short', day: 'numeric', month: 'short' })} · ${clock}`;
}

function dayKey(ms) {
  if (!ms) return '';
  const d = new Date(Number(ms));
  return `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`;
}

function dayDividerLabel(ms) {
  if (!ms) return '';
  const d = new Date(Number(ms));
  const now = new Date();
  if (d.toDateString() === now.toDateString()) return t('today');
  if (d.toDateString() === new Date(now.getTime() - 864e5).toDateString()) return t('yesterday');
  const opts = d.getFullYear() === now.getFullYear()
    ? { weekday: 'short', day: 'numeric', month: 'short' }
    : { day: 'numeric', month: 'short', year: 'numeric' };
  return fmtDate(ms, opts);
}

function fmtElapsed(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const pad = (n) => String(n).padStart(2, '0');
  return s < 3600 ? `${Math.floor(s / 60)}:${pad(s % 60)}` : `${Math.floor(s / 3600)}:${pad(Math.floor((s % 3600) / 60))}:${pad(s % 60)}`;
}

/* ---------- Agents ---------- */
const AGENT_NAMES = {
  codex: 'Codex', antigravity: 'Antigravity', claude: 'Claude',
  opencode2: 'OpenCode 2', opencode: 'OpenCode', hermes: 'Hermes', gemini: 'Gemini',
};
/** The same agent under its name in the limits list. */
const orderKey = (id) => (id === 'opencodeGo' || isOpenCode(id) ? 'opencode' : id);
/** A list in the order the person dragged the agents into. New ones come after, as they were. */
function inOrder(list, idOf) {
  const order = (S.prefs && S.prefs.agentOrder) || [];
  const rank = (x) => {
    const at = order.indexOf(orderKey(idOf(x)));
    return at < 0 ? order.length : at;
  };
  return order.length ? [...list].sort((a, b) => rank(a) - rank(b)) : list;
}
const installedAgents = () => inOrder((S.state && S.state.agents) || [], (a) => a.id);
const agentName = (id) => (installedAgents().find((a) => a.id === id) || {}).name || AGENT_NAMES[id] || id || '';
const agentKey = (id) => (AGENT_NAMES[id] ? String(id).replace(/2$/, '') : 'other');
const AGENT_LOGOS = { codex: 'codex.png', claude: 'claude.svg', antigravity: 'antigravity.png', opencode: 'opencode.png', hermes: 'hermes.png' };
/** An agent's own logo, or its first two letters when there is none. */
function mark(id, cls) {
  const key = agentKey(id);
  const logo = AGENT_LOGOS[key];
  const body = logo ? `<img src="icons/agents/${logo}" alt="" draggable="false">` : esc(agentName(id).slice(0, 2) || '?');
  return `<span class="mark ${logo ? 'logo' : ''} ${cls || ''}" data-agent="${key}" aria-hidden="true">${body}</span>`;
}

/** Agents the person wants to see when choosing one. `keep` stays in the list even if hidden. */
function shownAgents(keep) {
  const hidden = new Set((S.prefs && S.prefs.hiddenAgents) || []);
  const all = installedAgents();
  const list = all.filter((a) => !hidden.has(a.id) || a.id === keep);
  return list.length ? list : all;
}

// Each name keeps its own direction, so Latin names stay in order inside an Arabic line
const joinNames = (names) => names.map((n) => `\u2068${n}\u2069`).join(S.lang === 'ar' ? '، ' : ', ');

const orcaUp = () => !!(S.state && S.state.orca && S.state.orca.running);
const orcaStarting = () => !!(S.engineBusy || (S.state && S.state.orca && S.state.orca.starting));
const busyChats = () => (S.sessions || []).filter((x) => x.state === 'working' || x.state === 'waiting').length;

/** Percent used of one limit, 0 to 100. A limit whose reset time has passed starts again from 0,
    or is unknown when the reading is an old one: the agent may have been used elsewhere since. */
function usedOf(win, stale) {
  if (!win || win.usedPercent == null) return null;
  if (win.resetsAt && win.resetsAt < Date.now()) return stale ? null : 0;
  return Math.min(100, Math.max(0, Math.round(Number(win.usedPercent))));
}

/** The two limits every provider is shown with: `[{ key, used, resetsAt }]`, the 5-hour one first. */
function limitPair(p) {
  if (!p || !p.available) return [];
  const worst = (fits) => (p.buckets || []).map((b) => b.window).filter((w) => w && fits(w.windowMinutes || 0)).sort((a, b) => usedOf(b) - usedOf(a))[0];
  const day = 1440;
  return [
    ['short5h', p.session || worst((m) => m > 0 && m < day)],
    ['shortWeek', p.weekly || worst((m) => m >= day)],
  ]
    .map(([key, win]) => ({ key, used: usedOf(win, p.stale), resetsAt: (win && win.resetsAt) || 0 }))
    // A limit missing from a saved reading is unknown, not unused
    .filter((x, _, both) => x.used != null || (p.stale && both.some((y) => y.used != null)));
}

const providerOf = (agentId) => {
  const id = isOpenCode(agentId) ? 'opencodeGo' : agentId;
  return ((S.state && S.state.limits && S.state.limits.providers) || []).find((x) => x.id === id);
};

/** Blue while there is room, yellow when it is filling up, red when it is nearly full. */
const levelOf = (used) => (used >= 90 ? 'full' : used >= 70 ? 'mid' : '');
const meter = (used) => `<span class="meter ${levelOf(used)}"><i style="width:${used}%"></i></span>`;
const resetTitle = (x) => (x.resetsAt > Date.now() ? ` title="${esc(t('resets', fmtReset(x.resetsAt)))}"` : '');
const limitCells = (pair) =>
  pair
    .map((x) => `<span class="lim-cell"${resetTitle(x)}><small>${esc(t(x.key))}</small><em class="${levelOf(x.used)}">${x.used == null ? '—' : `${x.used}%`}</em>${meter(x.used || 0)}</span>`)
    .join('');

/* ---------- Models ---------- */
const isOpenCode = (id) => id === 'opencode2' || id === 'opencode';

/** Model list of an agent. Callers that ask at the same time share one request. */
function ensureModels(agentId, force) {
  if (!agentId) return Promise.resolve(null);
  const cached = S.models[agentId];
  // A failed list is kept for a moment too: screens redraw on every answer, and would ask again at once
  const ttl = cached && cached.error ? 5e3 : isOpenCode(agentId) ? 10e3 : 180e3;
  if (!force && cached && Date.now() - (S.modelsAt[agentId] || 0) < ttl) return Promise.resolve(cached);
  if (!S.modelLoads[agentId]) {
    S.modelLoads[agentId] = invoke('get_agent_models', { agent: agentId, force: !!force })
      .then((res) => {
        const empty = !(res && res.models && res.models.length);
        S.modelsAt[agentId] = Date.now();
        // Keep the last good list on screen when a refresh fails
        if (empty && res && res.error && cached && !cached.error) return cached;
        return (S.models[agentId] = res || { models: [], error: 'MODELS_EMPTY' });
      })
      .catch((err) => {
        S.modelsAt[agentId] = Date.now();
        return (S.models[agentId] = cached || { models: [], error: String(err) });
      })
      .finally(() => delete S.modelLoads[agentId]);
  }
  return S.modelLoads[agentId];
}

const modelList = (agentId) => (S.models[agentId] && S.models[agentId].models) || [];
const findModel = (agentId, id) => {
  const list = modelList(agentId);
  return list.find((m) => m.id === id) || list.find((m) => m.isDefault) || list[0] || null;
};

/** Drops a remembered model the agent no longer offers, e.g. after an update retired it. */
function keepKnownModel(sel) {
  const list = modelList(sel.agent);
  if (sel.model && list.length && !list.some((m) => m.id === sel.model)) {
    sel.model = '';
    sel.effort = '';
  }
  return sel;
}

function option(value, label, selected) {
  return `<option value="${esc(value)}"${selected ? ' selected' : ''}>${esc(label)}</option>`;
}

function modelOptions(agentId, current) {
  const list = modelList(agentId);
  const def = list.find((m) => m.isDefault);
  const groups = new Map();
  for (const m of list) {
    const g = m.group || '';
    if (!groups.has(g)) groups.set(g, []);
    groups.get(g).push(option(m.id, m.label || m.id, m.id === current));
  }
  let html = option('', def ? t('defaultIs', def.label || def.id) : t('defaultModel'), !current);
  for (const [name, rows] of groups) {
    html += groups.size > 1 && name ? `<optgroup label="${esc(name)}">${rows.join('')}</optgroup>` : rows.join('');
  }
  if (current && !list.some((m) => m.id === current)) html += option(current, current, true);
  return html;
}

function effortOptions(agentId, modelId, current) {
  const m = findModel(agentId, modelId);
  const efforts = (m && m.efforts) || [];
  if (!efforts.length) return '';
  const def = efforts.find((e) => e.value === m.defaultEffort);
  return (
    option('', def ? t('effortDefaultIs', def.label || def.value) : t('effortDefault'), !current) +
    efforts.map((e) => option(e.value, t('effortIs', e.label || e.value), e.value === current)).join('')
  );
}

/** Model and effort pickers, or the reason there are none. `pick` names the owner in the markup. */
function modelPickers(sel, pick) {
  const id = sel.agent;
  const info = S.models[id];
  if (!info) return `<span class="hint">${esc(t('loadingModels'))}</span>`;
  if (info.fixedModel) return `<span class="hint">${esc(t('fixedModel'))}</span>`;
  if (!modelList(id).length) {
    return `<button class="btn sm quiet" data-act="retry-models" data-agent-id="${esc(id)}" type="button">${IC.refresh} ${esc(t('modelsFailed'))}</button>`;
  }
  const efforts = effortOptions(id, sel.model, sel.effort);
  return (
    `<select class="sel" data-model-for="${pick}" data-agent-id="${esc(id)}" aria-label="${esc(t('model'))}">${modelOptions(id, sel.model)}</select>` +
    (efforts ? `<select class="sel" data-effort-for="${pick}" data-agent-id="${esc(id)}" aria-label="${esc(t('effort'))}">${efforts}</select>` : '')
  );
}

/* ---------- Page updates ---------- */
/** Replaces an element's content only when it changed, keeping keyboard focus where it was. */
function paint(el, html) {
  if (!el || el._html === html) return false;
  if (S.sorting && el.contains(S.sorting)) return false; // being rearranged by hand; drawn again on release
  const active = document.activeElement;
  const key = active && el.contains(active) ? active.dataset.focus || active.dataset.openId : null;
  el.innerHTML = html;
  el._html = html;
  if (key) $$('[data-focus],[data-open-id]', el).find((n) => (n.dataset.focus || n.dataset.openId) === key)?.focus();
  return true;
}

function autosize(el, max) {
  if (!el) return;
  el.style.height = 'auto';
  el.style.height = `${Math.min(el.scrollHeight, max)}px`;
}

async function savePrefs(patch) {
  S.prefs = Object.assign({ theme: S.theme, lang: S.lang }, S.prefs, patch);
  try {
    S.prefs = await invoke('save_prefs', { next: S.prefs });
  } catch (err) {
    toast(friendlyError(err), true);
  }
}
