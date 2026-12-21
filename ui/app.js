'use strict';

/* ==========================================================================
   Orca Control — Unified Minimalist Frontend (Tauri v2 + Rust Backend)
   ========================================================================== */

const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args || {});
const $ = (sel, root) => (root || document).querySelector(sel);
const $$ = (sel, root) => Array.from((root || document).querySelectorAll(sel));
const esc = (s) => window.MD.esc(s);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const IC = {
  sun: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"><circle cx="12" cy="12" r="4.5"/><path d="M12 2v2.5M12 19.5V22M4.93 4.93l1.77 1.77M17.3 17.3l1.77 1.77M2 12h2.5M19.5 12H22M4.93 19.07l1.77-1.77M17.3 6.7l1.77-1.77"/></svg>',
  moon: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"><path d="M20.5 14.5A8.5 8.5 0 1 1 9.5 3.5a6.8 6.8 0 0 0 11 11z"/></svg>',
  send: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 2L11 13"/><path d="M22 2l-7 20-4-9-9-4 20-7z"/></svg>',
  stop: '<svg width="13" height="13" viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="6" width="12" height="12" rx="2"/></svg>',
  ext: '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/></svg>',
  plus: '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>',
  folder: '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"><path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z"/></svg>',
  trash: '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"><path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14"/></svg>',
  sliders: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/></svg>',
  refresh: '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M20 11a8 8 0 0 0-14.5-4M4 4v4h4"/><path d="M4 13a8 8 0 0 0 14.5 4M20 20v-4h-4"/></svg>',
  play: '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M7 5l12 7-12 7V5z"/></svg>',
  mic: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="2.5" width="6" height="11" rx="3"/><path d="M5.5 10.5a6.5 6.5 0 0 0 13 0M12 17v4M8.5 21h7"/></svg>',
  repeat: '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M17 2l4 4-4 4"/><path d="M3 11V9a4 4 0 0 1 4-4h14"/><path d="M7 22l-4-4 4-4"/><path d="M21 13v2a4 4 0 0 1-4 4H3"/></svg>',
  x: '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>',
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
  modelCache: {}, // agentId -> { models: [...], supported }
  modelCacheAt: {}, // agentId -> timestamp ms
  modelLoading: new Set(),
  // Direct Hex voice dictation state
  hex: { state: 'idle', targetId: null, startedAt: 0, timer: null, level: 0 }, // 'idle' | 'recording' | 'transcribing'
  // New chat / room draft
  selectedAgents: [], // [{ agent, model, effort, role }]
  newRoomMode: 'team', // 'team' | 'parallel'
  newWorkspace: '',
  newPrompt: '',
  // Active single-chat composer selection
  selAgent: null,
  selModel: '',
  selEffort: '',
  // Optimistic / status flags
  sending: false,
  sendingText: null,
  echo: null,
  waitUntil: 0,
  waitBaseline: 0,
  starting: false,
  busyState: false,
  busySessions: false,
  busyDetail: false,
  popover: null, // { kind, anchorEl, data }
  lastRenderedMsgSig: '',
};

function t(key, ...args) {
  const dict = window.I18N[S.lang] || window.I18N.ar;
  const val = dict[key];
  if (typeof val === 'function') return val(...args);
  return val != null ? val : key;
}

function toast(msg, isErr) {
  const box = $('#toasts');
  if (!box) return;
  const el = document.createElement('div');
  el.className = 'toast' + (isErr ? ' err' : '');
  el.textContent = msg;
  box.appendChild(el);
  setTimeout(() => {
    el.style.opacity = '0';
    el.style.transition = 'opacity 0.2s';
    setTimeout(() => el.remove(), 220);
  }, 3600);
}

function friendlyError(err) {
  const msg = String(err && err.message ? err.message : err || '');
  if (msg.includes('ORCA_NOT_RUNNING')) return t('errOrcaDown');
  if (msg.includes('ORCA_NOT_INSTALLED')) return t('errOrcaMissing');
  if (msg.includes('ORCA_TIMEOUT')) return t('errOrcaTimeout');
  if (msg.includes('WORKSPACE_NOT_FOUND')) return t('errWorkspaceMissing');
  if (msg.includes('WORKSPACE_REGISTER_FAILED') || msg.includes('selector_not_found')) return t('errWorkspaceRegister');
  if (msg.includes('EMPTY_PROMPT')) return t('errEmpty');
  if (msg.includes('NO_AGENTS_SELECTED')) return t('errNoAgents');
  if (msg.includes('CLAUDE_SIGNIN_REQUIRED')) return `Claude: ${t('signin')}`;
  if (msg.includes('HEX_OFFLINE')) return t('errHexOffline');
  if (msg.includes('HEX_LISTENER_OFF')) return t('errHexListenerOff');
  if (msg.includes('BACKUP_AGENT_REQUIRED')) return t('autoNeedBackup');
  if (msg.includes('dictation-busy') || msg.includes('HEX_ALREADY_RECORDING') || msg.includes('service-capture-busy')) return t('errHexBusy');
  return msg || 'Error';
}

/* ---------- Time Formatters ---------- */
function locale() {
  return S.lang === 'ar' ? 'ar-EG-u-nu-latn' : 'en-US';
}
function fmtClock(ms) {
  if (!ms) return '';
  try {
    return new Intl.DateTimeFormat(locale(), { hour: 'numeric', minute: '2-digit' }).format(new Date(Number(ms)));
  } catch {
    return '';
  }
}
function relTime(ms) {
  if (!ms) return '';
  const diff = Date.now() - Number(ms);
  if (diff < 0) return fmtClock(ms);
  if (diff < 45000) return t('now');
  if (diff < 3600000) return t('minAgo', Math.max(1, Math.round(diff / 60000)));
  if (diff < 86400000) return t('hrAgo', Math.round(diff / 3600000));
  if (diff < 172800000) return t('yesterday');
  try {
    return new Intl.DateTimeFormat(locale(), { day: 'numeric', month: 'short' }).format(new Date(Number(ms)));
  } catch {
    return '';
  }
}
function fmtReset(ms) {
  if (!ms) return '';
  const d = new Date(Number(ms));
  const now = new Date();
  if (isNaN(d.getTime())) return '';
  const clock = fmtClock(ms);
  let dayLbl;
  if (d.toDateString() === now.toDateString()) dayLbl = `${t('today')} ${clock}`;
  else if (new Date(now.getTime() + 86400000).toDateString() === d.toDateString()) dayLbl = `${t('tomorrow')} ${clock}`;
  else {
    const wd = new Intl.DateTimeFormat(locale(), { weekday: 'short' }).format(d);
    dayLbl = `${wd} ${clock}`;
  }
  const diff = d.getTime() - now.getTime();
  if (diff > 0) {
    let mins = Math.max(1, Math.round(diff / 60000));
    const days = Math.floor(mins / 1440); mins -= days * 1440;
    const hrs = Math.floor(mins / 60); mins -= hrs * 60;
    dayLbl += ` · ${t('inDur', days, hrs, mins)}`;
  }
  return dayLbl;
}

/* ---------- Agents & Models ---------- */
function installedAgents() {
  return (S.state && S.state.agents) || [];
}
function agentDisplay(id) {
  const found = installedAgents().find((a) => a.id === id);
  if (found && found.name) return found.name;
  const fallback = {
    codex: 'Codex', antigravity: 'Antigravity', claude: 'Claude',
    opencode2: 'OpenCode 2', opencode: 'OpenCode', hermes: 'Hermes', gemini: 'Gemini',
  };
  return fallback[id] || id || 'Agent';
}
function agentMono(id) {
  const found = installedAgents().find((a) => a.id === id);
  if (found && found.monogram) return found.monogram;
  const fallback = { codex: 'CX', antigravity: 'AG', claude: 'CL', opencode2: 'O2', opencode: 'OC', hermes: 'HM', gemini: 'GM' };
  return fallback[id] || String(id || 'AI').slice(0, 2).toUpperCase();
}

function isDynamicModelAgent(agentId) {
  return agentId === 'opencode2' || agentId === 'opencode';
}

async function ensureModels(agentId, force) {
  if (!agentId) return { models: [], supported: false };
  const cached = S.modelCache[agentId];
  const age = Date.now() - (S.modelCacheAt[agentId] || 0);
  const ttl = isDynamicModelAgent(agentId) ? 10000 : 180000;
  if (!force && cached && cached.models && cached.models.length && age < ttl) {
    return cached;
  }
  if (S.modelLoading.has(agentId)) return cached || null;
  S.modelLoading.add(agentId);
  try {
    const res = await invoke('get_agent_models', { agent: agentId, force: !!force });
    if (res && res.models && res.models.length) {
      S.modelCache[agentId] = res;
      S.modelCacheAt[agentId] = Date.now();
    }
    return res || { models: [], supported: false };
  } catch {
    return cached || { models: [], supported: false };
  } finally {
    S.modelLoading.delete(agentId);
  }
}

function modelOptionsHtml(agentId, currentModel) {
  const cat = S.modelCache[agentId];
  const models = (cat && cat.models) || [];
  if (!models.length && S.modelLoading.has(agentId)) {
    return `<option value="">${esc(t('loadingModels'))}</option>`;
  }
  const defModel = models.find((m) => m.isDefault);
  const defLabel = defModel ? `${t('defaultModel')} (${defModel.label || defModel.id})` : t('defaultModel');
  let html = `<option value="">${esc(defLabel)}</option>`;
  let found = !currentModel;

  const uniqueGroups = new Set(models.map((m) => m.group).filter(Boolean));
  const hasGroups = uniqueGroups.size > 1;
  if (hasGroups) {
    const grouped = new Map();
    for (const m of models) {
      const g = m.group || 'Other';
      if (!grouped.has(g)) grouped.set(g, []);
      grouped.get(g).push(m);
    }
    for (const [gName, list] of grouped.entries()) {
      html += `<optgroup label="${esc(gName)}">`;
      for (const m of list) {
        const sel = currentModel === m.id ? ' selected' : '';
        if (sel) found = true;
        html += `<option value="${esc(m.id)}"${sel}>${esc(m.label || m.id)}</option>`;
      }
      html += `</optgroup>`;
    }
  } else {
    for (const m of models) {
      const sel = currentModel === m.id ? ' selected' : '';
      if (sel) found = true;
      html += `<option value="${esc(m.id)}"${sel}>${esc(m.label || m.id)}</option>`;
    }
  }
  if (!found && currentModel) {
    html += `<option value="${esc(currentModel)}" selected>${esc(currentModel)}</option>`;
  }
  return html;
}

function selectedModelObj(agentId, modelId) {
  const cat = S.modelCache[agentId];
  const models = (cat && cat.models) || [];
  return models.find((m) => m.id === modelId) || models.find((m) => m.isDefault) || models[0] || null;
}

function effortOptionsFor(agentId, modelId) {
  const chosen = selectedModelObj(agentId, modelId);
  return (chosen && chosen.efforts) || [];
}

function effortOptionsHtml(agentId, modelId, currentEffort) {
  const chosen = selectedModelObj(agentId, modelId);
  const efforts = (chosen && chosen.efforts) || [];
  if (!efforts.length) return '';
  const defEff = chosen && chosen.defaultEffort;
  const defMatch = defEff ? efforts.find((e) => e.value === defEff) : null;
  const defSuffix = defMatch ? ` (${defMatch.label || defMatch.value})` : '';
  let html = `<option value="">${esc(t('effort'))}: ${esc(t('defaultModel'))}${esc(defSuffix)}</option>`;
  for (const e of efforts) {
    const sel = currentEffort === e.value ? ' selected' : '';
    html += `<option value="${esc(e.value)}"${sel}>${esc(e.label || e.value)}</option>`;
  }
  return html;
}

/* ---------- Theme & Language ---------- */
function applyChromeLocale() {
  document.documentElement.lang = S.lang;
  document.documentElement.dir = S.lang === 'ar' ? 'rtl' : 'ltr';
  document.documentElement.dataset.theme = S.theme;
  document.title = S.lang === 'ar' ? 'أوركا — مركز التحكم' : 'Orca Control';

  $('#brandName').textContent = t('brand');
  $('#searchInput').placeholder = t('search');
  $('#newChatBtn').title = t('newChat');
  const rLim = $('#refreshLimitsBtn');
  if (rLim) rLim.title = t('refreshLimits');
  $('#themeBtn').innerHTML = S.theme === 'dark' ? IC.sun : IC.moon;
  $('#langBtn').textContent = S.lang === 'ar' ? 'EN' : 'ع';

  const scopes = {
    all: t('scopeAll'),
    live: t('scopeLive'),
    rooms: t('scopeRooms'),
    archive: t('scopeArchive'),
  };
  $$('#scopeFilters .seg-btn').forEach((btn) => {
    btn.textContent = scopes[btn.dataset.scope] || '';
    btn.classList.toggle('active', btn.dataset.scope === S.scope);
  });
}

async function persistPrefsPatch(patch) {
  const base = S.prefs || {};
  const next = Object.assign(
    {
      theme: S.theme,
      lang: S.lang,
      pinnedProviders: [],
      hiddenProviders: [],
      recentWorkspaces: [],
      lastWorkspace: S.newWorkspace || null,
      minimizeToTray: true,
      notifications: true,
      orcaPreferredMode: 'headless',
      lastSessionId: S.currentId,
    },
    base,
    patch || {}
  );
  S.prefs = next;
  try {
    S.prefs = await invoke('save_prefs', { next });
  } catch {
    // ignore save error
  }
}

/* ==========================================================================
   Top Bar: Limit Radar + Engine Status + Approvals Bar
   ========================================================================== */
function limitStatusText(code) {
  const map = {
    ok: t('live'),
    stale: t('stale'),
    fetching: t('fetching'),
    signin: t('signin'),
    no_subscription: t('noSub'),
    cli_missing: t('cliMissing'),
    orca_down: t('orcaDown'),
    unavailable: t('unavailable'),
  };
  return map[code] || t('unavailable');
}

function renderRadar() {
  const el = $('#limitRadar');
  if (!el) return;
  const providers = (S.state && S.state.limits && S.state.limits.providers) || [];
  const visible = providers.filter((p) => p.visible);
  if (!visible.length) {
    el.innerHTML = '';
    return;
  }
  el.innerHTML = visible
    .map((p) => {
      const sPct = p.session && p.session.usedPercent != null ? Math.round(p.session.usedPercent) : null;
      const wPct = p.weekly && p.weekly.usedPercent != null ? Math.round(p.weekly.usedPercent) : null;
      const maxPct = Math.max(sPct ?? -1, wPct ?? -1);
      let dotCls = '';
      let pillCls = '';
      let valTxt = '—';

      if (p.available) {
        dotCls = !p.live ? 'warn' : maxPct >= 85 ? 'bad' : maxPct >= 65 ? 'warn' : 'ok';
        pillCls = !p.live ? '' : maxPct >= 85 ? 'hot' : maxPct >= 65 ? 'warm' : '';
        if (sPct != null && wPct != null) valTxt = `${sPct}% · ${wPct}%`;
        else if (sPct != null) valTxt = `${sPct}%`;
        else if (wPct != null) valTxt = `${wPct}%`;
      } else {
        pillCls = 'dim';
        if (p.status === 'fetching') {
          dotCls = 'warn pulse';
          valTxt = '…';
        } else if (p.status === 'signin' || p.status === 'cli_missing') {
          dotCls = 'warn';
          valTxt = '!';
        } else {
          dotCls = '';
          valTxt = '—';
        }
      }
      return (
        `<button class="radar-pill ${pillCls}" data-pop="limit" data-provider="${esc(p.id)}" type="button">` +
        `<span class="sdot ${dotCls}"></span>` +
        `<span class="r-name">${esc(p.name)}</span>` +
        `<span class="r-val">${esc(valTxt)}</span>` +
        `</button>`
      );
    })
    .join('');
}

function renderEnginePill() {
  const btn = $('#engineBtn');
  const dot = $('#engineDot');
  const lbl = $('#engineLabel');
  if (!btn || !dot || !lbl) return;
  const o = (S.state && S.state.orca) || {};
  const diag = (S.state && S.state.diagnostics) || {};
  const running = !!o.running;
  const mode = o.mode || (running ? 'headless' : 'stopped');

  dot.className = 'sdot ' + (running ? 'ok' : 'bad');
  const modeTxt =
    mode === 'headless'
      ? t('engineHeadless')
      : mode === 'desktop'
        ? t('engineDesktop')
        : t('engineStopped');
  const ramTxt = running && o.ramMb ? ` · ${Math.round(o.ramMb)}M` : '';
  lbl.textContent = modeTxt + ramTxt;

  const oldBadge = btn.querySelector('.badge-dot');
  if (oldBadge) oldBadge.remove();
  if (diag.staleCount > 0) {
    const b = document.createElement('span');
    b.className = 'badge-dot';
    btn.appendChild(b);
  }
}

function renderApprovalBar() {
  const bar = $('#approvalBar');
  if (!bar) return;
  const prompts = (S.state && S.state.pendingPrompts) || [];
  if (!prompts.length) {
    bar.innerHTML = '';
    bar.classList.add('hidden');
    return;
  }
  bar.classList.remove('hidden');
  bar.innerHTML = prompts
    .map((p) => {
      const opts = (p.options || [])
        .map(
          (o, idx) =>
            `<button class="btn sm ${idx === 0 ? 'primary' : ''}" data-approve-sid="${esc(p.sessionId)}" data-approve-item="${esc(p.itemId)}" data-approve-rev="${esc(p.revision)}" data-approve-opt="${esc(o.id)}" data-approve-kind="${esc(p.kind)}" type="button">${esc(o.label)}</button>`
        )
        .join('');
      return (
        `<div class="approval-row">` +
        `<span class="sdot warn pulse"></span>` +
        `<span class="ap-agent">${esc(p.agentName || p.agent)}</span>` +
        `<span class="ap-title">${esc(p.title || t('waitingApproval'))}</span>` +
        `<div class="ap-actions">${opts}` +
        `<button class="btn sm ghost" data-open-id="${esc(p.id || 'orca:' + p.sessionId)}" type="button">${esc(t('openChat'))}</button>` +
        `</div></div>`
      );
    })
    .join('');
}

/* ==========================================================================
   Sidebar (Unified, Deduplicated, Dynamic Agent Filter)
   ========================================================================== */
function renderAgentFilterOptions() {
  const sel = $('#agentFilter');
  if (!sel) return;
  const seen = new Map();
  for (const a of installedAgents()) seen.set(a.id, a.name);
  for (const it of S.sessions || []) {
    if (it.agent && !seen.has(it.agent)) seen.set(it.agent, agentDisplay(it.agent));
  }
  const sig = JSON.stringify(Array.from(seen.entries())) + '|' + S.lang;
  if (sel.dataset.sig !== sig) {
    let html = `<option value="all">${esc(t('allAgents'))}</option>`;
    for (const [id, name] of seen.entries()) {
      html += `<option value="${esc(id)}">${esc(name)}</option>`;
    }
    sel.innerHTML = html;
    sel.dataset.sig = sig;
  }
  sel.value = S.agentFilter;
}

function renderSidebar() {
  renderAgentFilterOptions();
  const listEl = $('#sideList');
  if (!listEl) return;
  if (S.sessions === null) {
    listEl.innerHTML = `<div class="side-empty">${esc(t('loading'))}</div>`;
    return;
  }
  const q = S.query.trim().toLowerCase();
  const pendingSids = new Set(((S.state && S.state.pendingPrompts) || []).map((p) => 'orca:' + p.sessionId));
  const autoMap = (S.state && S.state.autoContinue) || {};

  const visible = S.sessions.filter((it) => {
    if (S.scope === 'live' && it.source !== 'orca') return false;
    if (S.scope === 'rooms' && it.source !== 'room') return false;
    if (S.scope === 'archive' && (it.source === 'orca' || it.source === 'room')) return false;
    if (S.agentFilter !== 'all') {
      const agents = it.agentsUsed && it.agentsUsed.length ? it.agentsUsed : [it.agent];
      if (!agents.includes(S.agentFilter)) return false;
    }
    if (q) {
      const hay = [it.title, it.workspace, it.agentName, it.lastMessage].filter(Boolean).join(' ').toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });

  if (!visible.length) {
    listEl.innerHTML = `<div class="side-empty">${esc(t('emptyList'))}</div>`;
    return;
  }

  listEl.innerHTML = visible
    .map((it) => {
      const active = S.mode === 'chat' && it.id === S.currentId;
      const waiting = pendingSids.has(it.id) || it.state === 'waiting';
      const working = it.state === 'working';
      const isRoom = !!it.isRoom || it.source === 'room';
      const mono = isRoom ? `${it.participantCount || 2}×` : (it.monogram || agentMono(it.agent));
      const metaBits = [];
      const acRule = it.sessionId ? autoMap[it.sessionId] : null;
      if (waiting) metaBits.push(`<span class="sdot bad pulse"></span><span>${esc(t('waitingApproval'))}</span>`);
      else if (working) metaBits.push(`<span class="sdot warn pulse"></span><span>${esc(t('working'))}</span>`);
      else if (isRoom && it.state === 'waiting_reset') {
        metaBits.push(`<span class="sdot warn pulse"></span><span>${esc(t('autoWaitingChip', fmtClock(it.resumeAt)))}</span>`);
      } else if (acRule && acRule.enabled && acRule.status === 'waiting_reset') {
        metaBits.push(`<span class="sdot warn pulse"></span><span>${esc(t('autoWaitingChip', fmtClock(acRule.resumeAt)))}</span>`);
      }
      metaBits.push(`<span>${esc(isRoom ? t('agentsCount', it.participantCount || 2) : (it.agentName || agentDisplay(it.agent)))}</span>`);
      if (it.updatedAt) metaBits.push(`<span>·</span><span>${esc(relTime(it.updatedAt))}</span>`);
      if (it.readOnly) metaBits.push(`<span>·</span><span>${esc(t('scopeArchive'))}</span>`);

      return (
        `<button class="s-item${active ? ' active' : ''}${it.readOnly ? ' readonly' : ''}" data-open-id="${esc(it.id)}" title="${esc(it.title || '')}" type="button">` +
        `<span class="mono-badge${isRoom ? ' accent' : ''}">${esc(mono)}</span>` +
        `<span class="s-body"><span class="s-title">${esc(it.title || t('newChat'))}</span>` +
        `<span class="s-meta">${metaBits.join('')}</span></span></button>`
      );
    })
    .join('');
}

/* ==========================================================================
   New Chat / Multi-Agent Room View
   ========================================================================== */
function ensureDefaultSelectedAgent() {
  const agents = installedAgents();
  if (!agents.length) return;
  S.selectedAgents = S.selectedAgents.filter((sa) => agents.some((a) => a.id === sa.agent && a.available));
  if (!S.selectedAgents.length) {
    const pick = agents.find((a) => a.available && a.default) || agents.find((a) => a.available) || agents[0];
    if (pick) S.selectedAgents.push({ agent: pick.id, model: '', effort: '' });
  }
}

async function renderNewChat(preserveFocus) {
  S.mode = 'new';
  S.currentId = null;
  S.detail = null;
  S.lastRenderedMsgSig = '';
  ensureDefaultSelectedAgent();

  // Preload (or silently re-sync dynamic) models for currently selected agents
  const now = Date.now();
  const needsLoad = S.selectedAgents.filter((sa) => {
    if (S.modelLoading.has(sa.agent)) return false;
    const cached = S.modelCache[sa.agent];
    if (!cached || !cached.models || !cached.models.length) return true;
    if (isDynamicModelAgent(sa.agent) && now - (S.modelCacheAt[sa.agent] || 0) >= 10000) return true;
    return false;
  });
  if (needsLoad.length) {
    const beforeSigs = new Map(
      needsLoad.map((sa) => [sa.agent, (S.modelCache[sa.agent]?.models || []).map((m) => m.id).join(',')])
    );
    Promise.all(needsLoad.map((sa) => ensureModels(sa.agent))).then(() => {
      if (S.mode !== 'new') return;
      const changed = needsLoad.some(
        (sa) => beforeSigs.get(sa.agent) !== (S.modelCache[sa.agent]?.models || []).map((m) => m.id).join(',')
      );
      if (changed) renderNewChat(true);
    });
  }

  const agents = installedAgents();
  const orcaDown = S.state && S.state.orca && !S.state.orca.running;
  const isMulti = S.selectedAgents.length > 1;
  const ws = S.newWorkspace || (S.prefs && S.prefs.lastWorkspace) || S.homePath || '~';
  S.newWorkspace = ws;
  const recents = ((S.prefs && S.prefs.recentWorkspaces) || []).slice(0, 5);

  const pillsHtml = agents
    .map((a) => {
      const sel = S.selectedAgents.some((x) => x.agent === a.id);
      return (
        `<button class="agent-toggle${sel ? ' selected' : ''}" data-toggle-agent="${esc(a.id)}"${a.available ? '' : ' disabled'} type="button">` +
        `<span class="sdot ${a.available ? 'ok' : 'warn'}"></span>` +
        `<span>${esc(a.name)}</span>` +
        `</button>`
      );
    })
    .join('');

  const cfgHtml = S.selectedAgents
    .map((sa, idx) => {
      const effHtml = effortOptionsHtml(sa.agent, sa.model, sa.effort);
      const isLead = isMulti && S.newRoomMode === 'team' && (sa.role === 'lead' || (!S.selectedAgents.some((x) => x.role === 'lead') && idx === 0));
      const roleChip =
        isMulti && S.newRoomMode === 'team'
          ? `<button class="chip clickable${isLead ? ' active' : ''}" data-new-lead="${esc(sa.agent)}" type="button">${esc(isLead ? t('roleLead') : t('roleAdvisor'))}</button>`
          : '';
      return (
        `<div class="cfg-row" data-cfg-agent="${esc(sa.agent)}">` +
        `<span class="mono-badge sm">${esc(agentMono(sa.agent))}</span>` +
        `<span class="cfg-name">${esc(agentDisplay(sa.agent))}</span>` +
        roleChip +
        `<select class="sel" data-new-model="${esc(sa.agent)}">${modelOptionsHtml(sa.agent, sa.model)}</select>` +
        (effHtml ? `<select class="sel effort-sel" data-new-effort="${esc(sa.agent)}">${effHtml}</select>` : '') +
        `</div>`
      );
    })
    .join('');

  const modeSegHtml = isMulti
    ? `<div class="seg compact">` +
        `<button class="seg-btn${S.newRoomMode === 'team' ? ' active' : ''}" data-new-room-mode="team" type="button">${esc(t('roomModeTeam'))}</button>` +
        `<button class="seg-btn${S.newRoomMode === 'parallel' ? ' active' : ''}" data-new-room-mode="parallel" type="button">${esc(t('roomModeDirect'))}</button>` +
      `</div>`
    : `<span>${esc(t('roomHint'))}</span>`;

  const recentHtml = recents.length
    ? `<div class="recent-folders">${recents
        .map((r) => {
          const short = r.replace(/[\\/]+$/, '').split(/[\\/]/).pop() || r;
          return `<button class="chip clickable" data-pick-recent="${esc(r)}" title="${esc(r)}" type="button">${IC.folder} ${esc(short)}</button>`;
        })
        .join('')}</div>`
    : '';

  const canvas = $('#chatCanvas');
  const prevCaret = preserveFocus && $('#newPrompt') ? $('#newPrompt').selectionStart : null;

  canvas.innerHTML =
    `<div class="new-view"><div class="new-inner">` +
    `<h1 class="new-title">${esc(isMulti ? `${t('roomBadge')} · ${t('agentsCount', S.selectedAgents.length)}` : t('newChat'))}</h1>` +
    (orcaDown
      ? `<div class="slim-banner accent" style="border-radius:8px;border:1px solid var(--accent-border)">` +
        `<span class="grow">${esc(t('errOrcaDown'))}</span>` +
        `<button class="btn sm primary" data-act="start-headless" type="button">${IC.play} ${esc(t('startHeadless'))}</button></div>`
      : '') +
    `<div class="field-row">` +
      `<div class="field-head"><span>${esc(t('agents'))}</span>${modeSegHtml}</div>` +
      `<div class="agent-pills">${pillsHtml}</div>` +
      `<div class="selected-configs">${cfgHtml}</div>` +
    `</div>` +
    `<div class="field-row">` +
      `<div class="field-head"><span>${esc(t('folder'))}</span></div>` +
      `<div class="folder-bar">` +
        `<input class="folder-input" id="workspaceInput" value="${esc(ws)}" spellcheck="false">` +
        `<button class="btn" data-act="browse-folder" type="button">${IC.folder} ${esc(t('browse'))}</button>` +
      `</div>` +
      recentHtml +
    `</div>` +
    `<div class="new-prompt-box">` +
      `<textarea id="newPrompt" placeholder="${esc(t('promptPlaceholder'))}" spellcheck="false">${esc(S.newPrompt)}</textarea>` +
      `<div class="new-prompt-bar">` +
        `<span class="mono" style="font-size:11px;color:var(--muted)">Enter ↵</span>` +
        `<div class="composer-right">` +
          `<span class="mic-wrap" data-mic-slot="newPrompt">${micSlotHtml('newPrompt')}</span>` +
          `<button class="btn primary" id="startChatBtn" data-act="start-chat"${S.starting || orcaDown ? ' disabled' : ''} type="button">${IC.send} ${esc(t('startBtn'))}</button>` +
        `</div>` +
      `</div>` +
    `</div>` +
    `</div></div>`;

  const ta = $('#newPrompt');
  if (ta) {
    autosize(ta, 240);
    ta.addEventListener('input', () => {
      S.newPrompt = ta.value;
      autosize(ta, 240);
    });
    ta.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        startNewConversation();
      }
    });
    if (prevCaret != null) {
      ta.focus();
      try { ta.setSelectionRange(prevCaret, prevCaret); } catch {}
    }
  }
  const wi = $('#workspaceInput');
  if (wi) wi.addEventListener('input', () => { S.newWorkspace = wi.value; });

  renderSidebar();
}

async function startNewConversation() {
  if (S.starting) return;
  const prompt = (S.newPrompt || '').trim();
  if (!prompt) { toast(t('errEmpty'), true); return; }
  if (!S.selectedAgents.length) { toast(t('errNoAgents'), true); return; }
  if (S.state && S.state.orca && !S.state.orca.running) { toast(t('errOrcaDown'), true); return; }

  S.starting = true;
  const btn = $('#startChatBtn');
  if (btn) btn.disabled = true;

  try {
    let res;
    if (S.selectedAgents.length === 1) {
      const a = S.selectedAgents[0];
      res = await invoke('launch_session', {
        agent: a.agent,
        workspace: S.newWorkspace || null,
        prompt,
        model: a.model || null,
        effort: a.effort || null,
      });
    } else {
      const hasLead = S.selectedAgents.some((x) => x.role === 'lead');
      res = await invoke('create_room', {
        participants: S.selectedAgents.map((a, idx) => ({
          agent: a.agent,
          model: a.model || null,
          effort: a.effort || null,
          role: (a.role === 'lead' || (!hasLead && idx === 0)) ? 'lead' : 'advisor',
        })),
        workspace: S.newWorkspace || null,
        prompt,
        mode: S.newRoomMode || 'team',
        autoExecute: false,
      });
    }
    S.starting = false;
    S.newPrompt = '';
    await refreshSessions(false);
    await openChat(res.id, { wait: true });
  } catch (err) {
    S.starting = false;
    if (btn) btn.disabled = false;
    toast(friendlyError(err), true);
  }
}

/* ==========================================================================
   Active Chat & Multi-Agent Room View
   ========================================================================== */
function isDetailWorking() {
  if (!S.detail || !S.detail.live) return false;
  if (S.detail.working) return true;
  if (S.waitUntil && Date.now() < S.waitUntil) return true;
  return false;
}

function buildChatSkeleton() {
  $('#chatCanvas').innerHTML =
    `<header class="chat-head" id="chatHead"><div class="chat-head-main"><h1 class="chat-title" id="chatTitle">${esc(t('loading'))}</h1><div class="chat-sub" id="chatSub"></div></div><div class="chat-actions" id="chatActions"></div></header>` +
    `<div id="roomBar" class="room-bar hidden"></div>` +
    `<div id="chatBanner" class="hidden"></div>` +
    `<div class="messages" id="messages"><div class="msg-inner" id="msgInner"><div class="center-state"><div class="spinner"></div></div></div></div>` +
    `<div class="composer-wrap hidden" id="composerWrap"></div>`;
}

async function openChat(id, opts) {
  opts = opts || {};
  if (!id) return;
  if (!opts.force && S.mode === 'chat' && S.currentId === id && S.detail) return;
  S.mode = 'chat';
  S.currentId = id;
  S.detail = null;
  S.selAgent = null;
  S.selModel = '';
  S.selEffort = '';
  S.sending = false;
  S.sendingText = null;
  S.echo = null;
  S.waitUntil = opts.wait ? Date.now() + 25000 : 0;
  S.waitBaseline = 0;
  S.lastRenderedMsgSig = '';

  persistPrefsPatch({ lastSessionId: id });
  buildChatSkeleton();
  renderSidebar();

  try {
    const detail = await invoke('get_session_detail', { id });
    if (S.currentId !== id || S.mode !== 'chat') return;
    S.detail = detail;
    if (!detail.isRoom && detail.live) {
      S.selAgent = detail.agent;
      S.selModel = detail.model || '';
      S.selEffort = detail.effort || '';
      ensureModels(detail.agent).then(() => {
        if (S.currentId === id && S.mode === 'chat') updateComposerControls();
      });
    }
    renderChatDetail(true);
  } catch (err) {
    if (S.currentId !== id || S.mode !== 'chat') return;
    $('#msgInner').innerHTML =
      `<div class="center-state"><p>${esc(friendlyError(err))}</p>` +
      `<button class="btn" data-act="retry-chat" type="button">${IC.refresh} ${esc(t('refreshNow'))}</button></div>`;
  }
}

function renderChatDetail(forceScroll) {
  const d = S.detail;
  if (!d || S.mode !== 'chat') return;

  // Header
  const titleEl = $('#chatTitle');
  if (titleEl) {
    titleEl.textContent = d.title || t('newChat');
    titleEl.dataset.editable = d.live ? '1' : '';
  }
  const subParts = [];
  if (d.isRoom) {
    subParts.push(`<span class="chip active">${esc(t('roomBadge'))}</span>`);
  } else {
    subParts.push(`<span class="chip">${esc(d.agentName || agentDisplay(d.agent))}</span>`);
  }
  if (d.workspace) subParts.push(`<span>${IC.folder} ${esc(d.workspace)}</span>`);
  if (d.contextUsage && d.live) subParts.push(`<span class="mono">${Math.round(d.contextUsage.percentage)}%</span>`);
  if (d.updatedAt) subParts.push(`<span>${esc(relTime(d.updatedAt))}</span>`);
  $('#chatSub').innerHTML = subParts.join('<span>·</span>');

  const ac =
    d.autoContinue ||
    (d.sessionId && S.state && S.state.autoContinue ? S.state.autoContinue[d.sessionId] : null);
  const actions = [];
  if (d.live && isDetailWorking()) {
    actions.push(`<button class="btn sm danger" data-act="cancel-chat" type="button">${IC.stop} ${esc(t('stopBtn'))}</button>`);
  }
  if (d.live && !d.isRoom) {
    if (ac && ac.enabled && ac.status === 'waiting_reset') {
      actions.push(
        `<button class="btn sm auto-on" data-pop="auto-continue" type="button"><span class="sdot warn pulse"></span> ${esc(t('autoWaitingChip', fmtClock(ac.resumeAt)))}</button>`
      );
    } else if (ac && ac.enabled) {
      actions.push(
        `<button class="btn sm auto-on" data-pop="auto-continue" type="button"><span class="sdot ok"></span> ${esc(t('autoContinue'))}</button>`
      );
    } else {
      actions.push(
        `<button class="btn sm ghost" data-pop="auto-continue" type="button">${IC.repeat} ${esc(t('autoContinue'))}</button>`
      );
    }
  }
  if (d.live) {
    actions.push(`<button class="btn sm" data-pop="add-agent" type="button">${IC.plus} ${esc(t('addAgent'))}</button>`);
  }
  if (d.live && !d.isRoom) {
    actions.push(`<button class="btn sm ghost" data-act="reveal" type="button">${IC.ext} ${esc(t('openInOrca'))}</button>`);
  }
  if (d.isRoom) {
    actions.push(`<button class="btn sm ghost" data-act="delete-room" title="${esc(t('deleteRoom'))}" type="button">${IC.trash}</button>`);
  }
  const actionsHtml = actions.join('');
  const actionsEl = $('#chatActions');
  if (actionsEl && actionsEl.dataset.html !== actionsHtml) {
    actionsEl.innerHTML = actionsHtml;
    actionsEl.dataset.html = actionsHtml;
  }

  // Room participants strip
  const roomBar = $('#roomBar');
  if (d.isRoom && d.participants) {
    roomBar.classList.remove('hidden');
    const isTeam = (d.roomMode || 'parallel') === 'team';
    const modeChip =
      `<button class="chip clickable mode-chip${isTeam ? ' active' : ''}" data-act="toggle-room-mode" type="button">` +
      `${esc(isTeam ? t('roomModeTeam') : t('roomModeDirect'))}</button>`;
    const autoRunChip = isTeam
      ? `<button class="chip clickable${d.autoExecute ? ' active' : ''}" data-act="toggle-room-auto" type="button">` +
        `${d.autoExecute ? '<span class="sdot ok"></span>' : ''}${esc(t('autoRunChip'))}</button>`
      : '';
    const chainCount = (d.leaderChain || []).length;
    const chainChip = isTeam
      ? `<button class="chip clickable${d.chainEnabled ? ' active' : ''}" data-pop="room-chain" type="button">` +
        `${d.chainEnabled ? '<span class="sdot ok"></span>' : ''}${esc(t('chainBtn'))}${d.chainEnabled && chainCount ? ` · ${chainCount}` : ''}</button>`
      : '';
    const partChips = d.participants
      .map((p) => {
        const meta = [p.model, p.effort].filter(Boolean).join(' · ');
        const isLead = isTeam && p.role === 'lead';
        const roleTag = isTeam
          ? `<span class="role-tag${isLead ? ' lead' : ''}">${esc(isLead ? t('roleLead') : t('roleAdvisor'))}</span>`
          : '';
        return (
          `<span class="chip clickable${p.active ? ' active' : ''}" data-toggle-speaker="${esc(p.agent)}" title="${esc(meta)}">` +
          (p.working ? `<span class="sdot warn pulse"></span>` : '') +
          `<span>${esc(p.name)}</span>` +
          roleTag +
          (meta ? `<span class="mono" style="font-size:10px;opacity:0.75">${esc(meta)}</span>` : '') +
          `<button class="btn ghost" style="height:18px;padding:0 3px;margin-inline-start:2px" data-pop="room-agent" data-ragent="${esc(p.agent)}" type="button">${IC.sliders}</button>` +
          `</span>`
        );
      })
      .join('');
    const roomHtml = modeChip + autoRunChip + chainChip + partChips;
    if (roomBar.dataset.html !== roomHtml) {
      roomBar.innerHTML = roomHtml;
      roomBar.dataset.html = roomHtml;
    }
  } else {
    roomBar.classList.add('hidden');
    roomBar.innerHTML = '';
    roomBar.dataset.html = '';
  }

  // Banner (archive / handoff)
  const banner = $('#chatBanner');
  let bannerHtml = '';
  if (!d.live) {
    bannerHtml =
      `<div class="slim-banner">` +
      `<span class="grow">${esc(t('archiveBanner'))}</span>` +
      `<button class="btn sm primary" data-act="continue-archive" type="button">${IC.plus} ${esc(t('continueNew'))}</button>` +
      `</div>`;
  } else if (!d.isRoom && S.selAgent && S.selAgent !== d.agent) {
    bannerHtml =
      `<div class="slim-banner accent">` +
      `<span class="grow">${esc(t('handoffBanner', agentDisplay(S.selAgent)))}</span>` +
      `<button class="btn sm ghost" data-act="cancel-handoff" type="button">${esc(t('cancel'))}</button>` +
      `</div>`;
  } else if (d.isRoom && d.workflow && d.workflow.waitingReset) {
    const targetName = d.workflow.resumeAgentName || agentDisplay(d.workflow.resumeAgent || d.workflow.leadAgent);
    bannerHtml =
      `<div class="slim-banner accent">` +
      `<span class="sdot warn pulse"></span>` +
      `<span class="grow">${esc(t('autoWaitingBanner', targetName, fmtReset(d.workflow.resumeAt)))}</span>` +
      `<button class="btn sm ghost" data-act="cancel-chat" type="button">${esc(t('cancel'))}</button>` +
      `</div>`;
  } else if (!d.isRoom && ac && ac.enabled && ac.status === 'waiting_reset') {
    const targetName = agentDisplay(ac.resumeAgent || d.agent);
    bannerHtml =
      `<div class="slim-banner accent">` +
      `<span class="sdot warn pulse"></span>` +
      `<span class="grow">${esc(t('autoWaitingBanner', targetName, fmtReset(ac.resumeAt)))}</span>` +
      `<button class="btn sm ghost" data-act="clear-auto" type="button">${esc(t('cancel'))}</button>` +
      `</div>`;
  }
  banner.innerHTML = bannerHtml;
  banner.classList.toggle('hidden', !bannerHtml);

  // Messages
  renderMessages(forceScroll);

  // Composer
  ensureComposer();
  updateComposerControls();
}

function stageLabel(stageKey) {
  const map = {
    planning: t('stagePlanning'),
    discussing: t('stageDiscussing'),
    advising: t('stageAdvising'),
    executing: t('stageExecuting'),
    reviewing: t('stageReviewing'),
    fixing: t('stageFixing'),
    approved: t('stageApproved'),
    completed: t('stageCompleted'),
    cancelled: t('stageCancelled'),
    limit_muted: t('stageLimitMuted'),
    leader_handoff: t('stageLeaderHandoff'),
    waiting_reset: t('stageWaitingReset'),
    resumed: t('stageResumed'),
    limit_paused: t('stageLimitPaused'),
  };
  return map[stageKey] || stageKey || '';
}

function renderMessages(forceScroll) {
  const scrollBox = $('#messages');
  const inner = $('#msgInner');
  const d = S.detail;
  if (!scrollBox || !inner || !d) return;

  const items = d.items || [];
  const pending = d.pendingPrompts || [];
  const working = isDetailWorking();
  const totalChars = items.reduce((acc, it) => acc + (it.text ? it.text.length : 0), 0);
  const sig = JSON.stringify([
    items.length,
    totalChars,
    pending.length,
    working,
    d.workflow?.stage || '',
    (d.workflow?.waitingNames || []).join(','),
    S.sendingText || '',
    S.echo ? S.echo.text : '',
    S.lang,
  ]);
  if (!forceScroll && sig === S.lastRenderedMsgSig) return;
  S.lastRenderedMsgSig = sig;

  const nearBottom = scrollBox.scrollHeight - scrollBox.scrollTop - scrollBox.clientHeight < 150;
  const html = [];
  let curAgent = (d.agentsUsed && d.agentsUsed[0]) || d.agent || 'codex';

  for (const it of items) {
    if (it.type === 'message') {
      if (it.role === 'user') {
        html.push(`<div class="msg user"><div class="bubble md">${window.MD.render(it.text, t('copy'))}</div></div>`);
      } else {
        const aId = it.agent || curAgent;
        const aName = it.agentName || agentDisplay(aId);
        const mono = it.monogram || agentMono(aId);
        const mInfo = [it.model, it.effort].filter(Boolean).join(' · ');
        const tm = it.at ? `<time>${esc(fmtClock(it.at))}</time>` : '';
        html.push(
          `<div class="msg assistant">` +
          `<div class="msg-who"><span class="mono-badge sm">${esc(mono)}</span><span class="w-agent">${esc(aName)}</span>` +
          (mInfo ? `<span class="w-model">${esc(mInfo)}</span>` : '') +
          `${tm}</div>` +
          `<div class="md">${window.MD.render(it.text, t('copy'))}</div></div>`
        );
      }
    } else if (it.type === 'switch') {
      if (it.to) curAgent = it.to;
      html.push(`<div class="msg-switch">${esc(t('switched', agentDisplay(it.from), agentDisplay(it.to)))}</div>`);
    } else if (it.type === 'stage') {
      const lbl = stageLabel(it.stage);
      const who = it.text || it.agentName || '';
      const txt = who && lbl ? `${lbl} · ${who}` : (lbl || who);
      html.push(`<div class="msg-switch">${esc(txt)}</div>`);
    } else if (it.type === 'divider') {
      html.push(`<div class="msg-divider">${esc(it.hiddenCount ? t('hiddenMsgs', it.hiddenCount) : (it.text || '…'))}</div>`);
    } else if (it.type === 'note') {
      html.push(`<div class="msg-note${it.tone === 'error' ? ' err' : ''}">${esc(it.text)}</div>`);
    }
  }

  // Inline approval / question cards
  for (const pr of pending) {
    const sid = pr.sessionId || d.sessionId;
    const optsHtml = (pr.options || [])
      .map(
        (o, idx) =>
          `<button class="btn sm ${idx === 0 ? 'primary' : ''}" data-approve-sid="${esc(sid)}" data-approve-item="${esc(pr.itemId)}" data-approve-rev="${esc(pr.revision)}" data-approve-opt="${esc(o.id)}" data-approve-kind="${esc(pr.kind)}" type="button">${esc(o.label)}</button>`
      )
      .join('');
    html.push(
      `<div class="prompt-card">` +
      `<div class="prompt-card-head"><span class="sdot warn pulse"></span><span>${esc(pr.title || t('waitingApproval'))}</span></div>` +
      (pr.description ? `<p class="prompt-card-desc">${esc(pr.description)}</p>` : '') +
      `<div class="prompt-card-actions">${optsHtml}</div></div>`
    );
  }

  // Optimistic user bubble
  if (S.sendingText) {
    html.push(`<div class="msg user pending"><div class="bubble md">${window.MD.render(S.sendingText, t('copy'))}</div></div>`);
  } else if (S.echo) {
    const present = items.some((x) => x.role === 'user' && String(x.text || '').trim() === S.echo.text);
    if (!present) {
      html.push(`<div class="msg user pending"><div class="bubble md">${window.MD.render(S.echo.text, t('copy'))}</div></div>`);
    }
  }

  if (working) {
    let who;
    if (d.isRoom && d.workflow && d.workflow.active) {
      const st = stageLabel(d.workflow.stage);
      const names = (d.workflow.waitingNames || []).join(' · ');
      who = names ? `${st} · ${names}` : st;
    } else if (d.isRoom) {
      who = (d.participants || []).filter((p) => p.working).map((p) => p.name).join(' · ') || t('working');
    } else {
      who = `${agentDisplay(d.agent)} ${t('working')}`;
    }
    html.push(`<div class="working-row"><span class="dots"><i></i><i></i><i></i></span><span>${esc(who)}</span></div>`);
  }

  inner.innerHTML = html.length ? html.join('') : `<div class="center-state"><p>${esc(t('emptyChat'))}</p></div>`;
  if (forceScroll || nearBottom) {
    requestAnimationFrame(() => { scrollBox.scrollTop = scrollBox.scrollHeight; });
  }
}

function ensureComposer() {
  const wrap = $('#composerWrap');
  const d = S.detail;
  if (!wrap || !d) return;
  if (!d.live) {
    wrap.classList.add('hidden');
    wrap.innerHTML = '';
    wrap.dataset.key = '';
    return;
  }
  wrap.classList.remove('hidden');
  const key = `${d.isRoom ? 'room' : 'chat'}|${S.currentId}`;
  if (wrap.dataset.key === key && $('#chatInput')) return;
  wrap.dataset.key = key;

  wrap.innerHTML =
    `<div class="composer-inner"><div class="composer-box">` +
    `<div id="queueStrip" class="queue-strip hidden"></div>` +
    `<textarea id="chatInput" rows="1" placeholder="${esc(t('promptPlaceholder'))}" spellcheck="false"></textarea>` +
    `<div class="composer-bar">` +
      `<div class="composer-left" id="composerLeft"></div>` +
      `<div class="composer-right">` +
        `<span class="mic-wrap" data-mic-slot="chatInput">${micSlotHtml('chatInput')}</span>` +
        `<button class="btn danger sm composer-stop hidden" id="composerStopBtn" data-act="cancel-chat" type="button">${IC.stop} ${esc(t('stopBtn'))}</button>` +
        `<button class="btn primary sm" id="sendBtn" data-act="send" type="button">${IC.send} ${esc(t('sendBtn'))}</button>` +
      `</div>` +
    `</div>` +
    `</div></div>`;

  const ta = $('#chatInput');
  ta.addEventListener('input', () => { autosize(ta, 180); syncSendBtn(); });
  ta.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      sendActiveMessage();
    }
  });
}

function updateComposerControls() {
  const left = $('#composerLeft');
  const d = S.detail;
  if (!left || !d || !d.live) return;

  // Queued messages strip inside Room composer
  const qStrip = $('#queueStrip');
  if (qStrip) {
    const queued = (d.isRoom && Array.isArray(d.queuedMessages)) ? d.queuedMessages : [];
    if (queued.length) {
      const qHtml = queued
        .map(
          (q) =>
            `<span class="queue-pill">` +
            `<span class="q-lbl">${esc(t('queuedLabel'))}</span>` +
            `<span class="q-txt" title="${esc(q.text)}">${esc(q.text)}</span>` +
            `<button class="q-del" data-cancel-queue="${esc(q.id)}" type="button">${IC.x}</button>` +
            `</span>`
        )
        .join('');
      if (qStrip.dataset.html !== qHtml) {
        qStrip.innerHTML = qHtml;
        qStrip.dataset.html = qHtml;
      }
      qStrip.classList.remove('hidden');
    } else {
      qStrip.classList.add('hidden');
      if (qStrip.dataset.html) {
        qStrip.innerHTML = '';
        qStrip.dataset.html = '';
      }
    }
  }

  if (d.isRoom) {
    if ((d.roomMode || 'parallel') === 'team') {
      const lead = (d.participants || []).find((p) => p.role === 'lead') || (d.participants || [])[0];
      const leadName = lead ? lead.name : '';
      const idleWithHistory =
        !isDetailWorking() &&
        !(d.workflow && d.workflow.waitingReset) &&
        (d.items || []).some((it) => it.role === 'assistant');
      const roomCtrlHtml =
        `<span class="chip active">${esc(t('teamComposerHint', leadName))}</span>` +
        (idleWithHistory
          ? `<button class="btn sm" data-act="room-discuss" type="button">${IC.repeat} ${esc(t('discussRoundBtn'))}</button>` +
            `<button class="btn sm auto-on" data-act="room-execute" type="button">${IC.play} ${esc(t('executeLeadBtn', leadName))}</button>`
          : '');
      if (left.dataset.html !== roomCtrlHtml) {
        left.innerHTML = roomCtrlHtml;
        left.dataset.html = roomCtrlHtml;
      }
    } else {
      const activeCount = (d.participants || []).filter((p) => p.active).length;
      const directHtml = `<span class="chip">${esc(t('multiSendHint', activeCount))}</span>`;
      if (left.dataset.html !== directHtml) {
        left.innerHTML = directHtml;
        left.dataset.html = directHtml;
      }
    }
  } else {
    const agents = installedAgents();
    const curA = S.selAgent || d.agent;
    const agentOpts = agents
      .map((a) => `<option value="${esc(a.id)}"${a.id === curA ? ' selected' : ''}${a.available ? '' : ' disabled'}>${esc(a.name)}</option>`)
      .join('');
    const effHtml = effortOptionsHtml(curA, S.selModel, S.selEffort);
    const modelIdsSig = (S.modelCache[curA]?.models || []).map((m) => m.id).join(',');
    const sig = `${curA}|${S.selModel}|${S.selEffort}|${modelIdsSig}|${S.modelLoading.has(curA)}|${agents.length}|${S.lang}`;
    if (left.dataset.sig !== sig) {
      left.dataset.sig = sig;
      left.innerHTML =
        `<select class="sel" id="chatAgentSel">${agentOpts}</select>` +
        `<select class="sel" id="chatModelSel">${modelOptionsHtml(curA, S.selModel)}</select>` +
        (effHtml ? `<select class="sel" id="chatEffortSel">${effHtml}</select>` : '');

      $('#chatAgentSel')?.addEventListener('change', async (e) => {
        S.selAgent = e.target.value;
        S.selModel = '';
        S.selEffort = '';
        await ensureModels(S.selAgent);
        renderChatDetail(false);
      });
      $('#chatModelSel')?.addEventListener('change', (e) => {
        S.selModel = e.target.value;
        S.selEffort = '';
        updateComposerControls();
      });
      $('#chatEffortSel')?.addEventListener('change', (e) => {
        S.selEffort = e.target.value;
      });
    }
  }
  syncSendBtn();
}

function syncSendBtn() {
  const ta = $('#chatInput');
  const btn = $('#sendBtn');
  const stopBtn = $('#composerStopBtn');
  if (!ta || !btn || !S.detail) return;
  const orcaDown = S.state && S.state.orca && !S.state.orca.running;
  const working = isDetailWorking();
  if (stopBtn) stopBtn.classList.toggle('hidden', !working);
  // Keep Send enabled even while working so the user can queue or steer a follow-up anytime!
  btn.disabled = orcaDown || S.sending || !ta.value.trim();
}

async function sendActiveMessage() {
  const d = S.detail;
  const ta = $('#chatInput');
  if (!d || !d.live || !ta || S.sending) return;
  const text = ta.value.trim();
  if (!text) return;
  if (S.state && S.state.orca && !S.state.orca.running) { toast(t('errOrcaDown'), true); return; }

  const wasWorking = isDetailWorking();
  S.sending = true;
  if (!d.isRoom || !wasWorking) {
    S.sendingText = text;
  }
  S.waitBaseline = (d.items || []).filter((x) => x.role === 'assistant').length;
  ta.value = '';
  autosize(ta, 180);
  syncSendBtn();
  renderMessages(true);

  try {
    if (d.isRoom) {
      const res = await invoke('send_room_message', { roomId: S.currentId, text, targetAgents: null });
      S.sending = false;
      S.sendingText = null;
      if (res && res.queued) {
        toast(t('queuedToast'));
      } else {
        S.echo = { text, at: Date.now() };
        S.waitUntil = Date.now() + 20000;
      }
    } else {
      await invoke('send_message', {
        id: S.currentId,
        text,
        agent: S.selAgent || d.agent,
        model: S.selModel || null,
        effort: S.selEffort || null,
      });
      S.sending = false;
      S.sendingText = null;
      S.echo = { text, at: Date.now() };
      S.waitUntil = Date.now() + 30000;
    }
    await refreshDetail();
    refreshSessions(false);
  } catch (err) {
    S.sending = false;
    S.sendingText = null;
    if (!ta.value.trim()) { ta.value = text; autosize(ta, 180); }
    toast(friendlyError(err), true);
  } finally {
    syncSendBtn();
    renderMessages(false);
  }
}

/* ==========================================================================
   Popovers (Limit Details / Engine / Settings / Add Agent / Room Agent)
   ========================================================================== */
function closePopover() {
  S.popover = null;
  $('#popover').classList.add('hidden');
  $('#popoverBackdrop').classList.add('hidden');
}

function cloneRect(r) {
  if (!r || (r.width === 0 && r.height === 0)) return null;
  return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, width: r.width, height: r.height };
}

function resolveAnchorRect(anchorEl, kind, fallbackRect) {
  if (anchorEl && anchorEl.isConnected) {
    const r = cloneRect(anchorEl.getBoundingClientRect());
    if (r) return r;
  }
  if (kind && kind !== 'limit' && kind !== 'room-agent') {
    const live = document.querySelector(`[data-pop="${kind}"]`);
    if (live && live.isConnected) {
      const r = cloneRect(live.getBoundingClientRect());
      if (r) return r;
    }
  }
  if (S.popover && S.popover.kind === kind && S.popover.rect) {
    return S.popover.rect;
  }
  return fallbackRect || null;
}

function openPopover(anchorEl, html, kind, data, fallbackRect) {
  const pop = $('#popover');
  const back = $('#popoverBackdrop');
  const rect = resolveAnchorRect(anchorEl, kind, fallbackRect);
  S.popover = { kind, anchorEl, data, rect };
  pop.innerHTML = html;
  pop.classList.remove('hidden');
  back.classList.remove('hidden');

  const pw = pop.offsetWidth || 300;
  const ph = pop.offsetHeight || 220;
  if (!rect) return;
  let left = S.lang === 'ar' ? rect.left : rect.right - pw;
  if (left + pw > window.innerWidth - 10) left = window.innerWidth - pw - 10;
  if (left < 10) left = 10;
  let top = rect.bottom + 6;
  if (top + ph > window.innerHeight - 10) top = Math.max(10, rect.top - ph - 6);
  pop.style.left = `${Math.round(left)}px`;
  pop.style.top = `${Math.round(top)}px`;
}

function limitWindowBar(label, win, live) {
  if (!win || win.usedPercent == null) return '';
  const pct = Math.max(0, Math.min(100, Number(win.usedPercent)));
  const shown = Number.isInteger(pct) ? String(pct) : pct.toFixed(1);
  const cls = !live ? 'stale' : pct >= 85 ? 'hot' : pct >= 65 ? 'warm' : '';
  return (
    `<div class="lim-block">` +
    `<div class="lim-top"><span>${esc(label)}</span><strong>${shown}%</strong></div>` +
    `<div class="bar ${cls}"><i style="width:${pct}%"></i></div>` +
    (win.resetsAt ? `<div class="lim-reset">${esc(t('resets'))}: ${esc(fmtReset(win.resetsAt))}</div>` : '') +
    `</div>`
  );
}

function openLimitPopover(anchorEl, providerId) {
  const providers = (S.state && S.state.limits && S.state.limits.providers) || [];
  const p = providers.find((x) => x.id === providerId);
  if (!p) return;
  let body = '';
  if (p.available) {
    if (Array.isArray(p.buckets) && p.buckets.length) {
      body = p.buckets.map((b) => limitWindowBar(b.name, b.window, p.live)).join('');
    } else {
      body = limitWindowBar(t('session5h'), p.session, p.live) + limitWindowBar(t('weeklyLimit'), p.weekly, p.live);
    }
  } else {
    body = `<div class="pop-row"><span>${esc(limitStatusText(p.status))}</span></div>`;
  }

  const html =
    `<div class="pop-head"><span>${esc(p.name)}${p.plan ? ` · ${esc(p.plan)}` : ''}</span><span class="chip">${esc(limitStatusText(p.status))}</span></div>` +
    body +
    `<div class="pop-sep"></div>` +
    `<div class="pop-actions">` +
    `<button class="btn sm ghost" data-toggle-provider="${esc(p.id)}" type="button">${esc(p.visible ? t('hideFromBar') : t('showInBar'))}</button>` +
    `</div>`;
  openPopover(anchorEl, html, 'limit', providerId);
}

function openEnginePopover(anchorEl) {
  const o = (S.state && S.state.orca) || {};
  const diag = (S.state && S.state.diagnostics) || {};
  const running = !!o.running;
  const mode = o.mode || 'stopped';
  const html =
    `<div class="pop-head"><span>${esc(t('engineTitle'))}</span><span class="chip">${esc(running ? (mode === 'headless' ? t('engineHeadless') : t('engineDesktop')) : t('engineStopped'))}</span></div>` +
    `<div class="pop-row"><span>${esc(t('version'))}</span><b class="mono">${esc(o.version || '—')}</b></div>` +
    `<div class="pop-row"><span>${esc(t('ramUsage'))}</span><b class="mono">${running && o.ramMb ? `${Math.round(o.ramMb)} MB` : '—'}</b></div>` +
    `<div class="pop-sep"></div>` +
    `<div class="pop-actions">` +
      `<button class="btn sm${mode !== 'headless' ? ' primary' : ''}" data-act="start-headless" type="button">${IC.play} ${esc(t('startHeadless'))}</button>` +
      `<button class="btn sm" data-act="start-desktop" type="button">${IC.ext} ${esc(t('startDesktop'))}</button>` +
      (running ? `<button class="btn sm danger" data-act="stop-orca" type="button">${IC.stop} ${esc(t('stopOrca'))}</button>` : '') +
      `<div class="pop-sep"></div>` +
      (diag.staleCount > 0
        ? `<button class="btn sm primary" data-act="repair-paths" type="button">${IC.refresh} ${esc(t('repairPaths'))} (${diag.staleCount})</button>`
        : `<button class="btn sm ghost" data-act="repair-paths" type="button">${IC.refresh} ${esc(t('repairPaths'))}</button>`) +
      `<button class="btn sm ghost" data-act="apply-lowram" type="button">${esc(diag.lowRamApplied ? `✓ ${t('lowRamOn')}` : t('lowRamMode'))}</button>` +
    `</div>`;
  openPopover(anchorEl, html, 'engine');
}

function openSettingsPopover(anchorEl) {
  const prefs = S.prefs || {};
  const providers = (S.state && S.state.limits && S.state.limits.providers) || [];
  const provRows = providers
    .map(
      (p) =>
        `<label class="switch-row"><span>${esc(p.name)}</span>` +
        `<input type="checkbox" data-pref-provider="${esc(p.id)}"${p.visible ? ' checked' : ''}></label>`
    )
    .join('');
  const html =
    `<div class="pop-head"><span>${esc(t('settingsTitle'))}</span><button class="btn sm ghost" data-act="refresh-all" type="button">${IC.refresh}</button></div>` +
    `<label class="switch-row"><span>${esc(t('minimizeToTray'))}</span><input type="checkbox" id="prefTray"${prefs.minimizeToTray !== false ? ' checked' : ''}></label>` +
    `<label class="switch-row"><span>${esc(t('notifications'))}</span><input type="checkbox" id="prefNotif"${prefs.notifications !== false ? ' checked' : ''}></label>` +
    `<div class="pop-sep"></div>` +
    `<div style="font-size:11.5px;color:var(--muted);font-weight:600">${esc(t('radarProviders'))}</div>` +
    provRows;
  openPopover(anchorEl, html, 'settings');
}

async function openAutoContinuePopover(anchorEl) {
  const d = S.detail;
  if (!d || !d.live || d.isRoom) return;
  const initialRect = cloneRect(anchorEl?.getBoundingClientRect());
  const existing =
    d.autoContinue ||
    (d.sessionId && S.state && S.state.autoContinue ? S.state.autoContinue[d.sessionId] : null);
  const candidates = installedAgents().filter((a) => a.available && a.id !== d.agent);

  const draft = {
    mode: (existing && existing.mode) || (candidates.length ? 'smart' : 'wait'),
    backupAgent:
      (existing && existing.backupAgent && candidates.some((c) => c.id === existing.backupAgent)
        ? existing.backupAgent
        : candidates[0]?.id || ''),
    backupModel: (existing && existing.backupModel) || '',
    backupEffort: (existing && existing.backupEffort) || '',
    prompt: (existing && existing.prompt) || '',
    maxRounds: (existing && existing.maxRounds) || 3,
    keepAwake: existing ? existing.keepAwake !== false : true,
  };

  if (draft.backupAgent) await ensureModels(draft.backupAgent);

  const renderPop = () => {
    const needsBackup = draft.mode === 'smart' || draft.mode === 'handoff';
    const backupOpts = candidates
      .map(
        (a) =>
          `<option value="${esc(a.id)}"${a.id === draft.backupAgent ? ' selected' : ''}>${esc(a.name)}</option>`
      )
      .join('');
    const effHtml = draft.backupAgent
      ? effortOptionsHtml(draft.backupAgent, draft.backupModel, draft.backupEffort)
      : '';
    const roundBadge =
      existing && existing.enabled && existing.roundsUsed > 0
        ? `<span class="chip mono">${existing.roundsUsed}/${existing.maxRounds || 3}</span>`
        : '';

    const html =
      `<div class="pop-head"><span>${esc(t('autoTitle'))}</span>${roundBadge}</div>` +
      `<div class="seg" id="acModeSeg">` +
        `<button class="seg-btn${draft.mode === 'smart' ? ' active' : ''}" data-ac-mode="smart" type="button">${esc(t('autoModeSmart'))}</button>` +
        `<button class="seg-btn${draft.mode === 'wait' ? ' active' : ''}" data-ac-mode="wait" type="button">${esc(t('autoModeWait'))}</button>` +
        `<button class="seg-btn${draft.mode === 'handoff' ? ' active' : ''}" data-ac-mode="handoff" type="button">${esc(t('autoModeHandoff'))}</button>` +
      `</div>` +
      (needsBackup && candidates.length
        ? `<div class="pop-field-lbl">${esc(t('autoBackupAgent'))}</div>` +
          `<select class="sel" id="acBackupSel">${backupOpts}</select>` +
          `<select class="sel" id="acModelSel">${modelOptionsHtml(draft.backupAgent, draft.backupModel)}</select>` +
          (effHtml ? `<select class="sel" id="acEffortSel">${effHtml}</select>` : '')
        : '') +
      `<input class="pop-input" id="acPromptIn" value="${esc(draft.prompt)}" placeholder="${esc(t('autoPromptPlaceholder'))}" spellcheck="false">` +
      `<div class="pop-row">` +
        `<span>${esc(t('autoMaxRounds'))}</span>` +
        `<select class="sel" id="acRoundsSel" style="width:74px">` +
          [1, 2, 3, 5]
            .map((n) => `<option value="${n}"${Number(draft.maxRounds) === n ? ' selected' : ''}>${n}</option>`)
            .join('') +
        `</select>` +
      `</div>` +
      `<label class="switch-row"><span>${esc(t('autoKeepAwake'))}</span><input type="checkbox" id="acAwakeChk"${draft.keepAwake ? ' checked' : ''}></label>` +
      `<div class="pop-actions-row">` +
        `<button class="btn primary sm" id="acSaveBtn" type="button">${esc(t('save'))}</button>` +
        (existing && existing.enabled
          ? `<button class="btn danger sm" id="acOffBtn" type="button">${esc(t('autoDisable'))}</button>`
          : '') +
      `</div>`;

    openPopover(anchorEl, html, 'auto-continue', null, initialRect);

    $$('#acModeSeg [data-ac-mode]').forEach((btn) => {
      btn.addEventListener('click', async () => {
        draft.mode = btn.dataset.acMode;
        if ((draft.mode === 'smart' || draft.mode === 'handoff') && draft.backupAgent) {
          await ensureModels(draft.backupAgent);
        }
        renderPop();
      });
    });
    $('#acBackupSel')?.addEventListener('change', async (e) => {
      draft.backupAgent = e.target.value;
      draft.backupModel = '';
      draft.backupEffort = '';
      await ensureModels(draft.backupAgent);
      renderPop();
    });
    $('#acModelSel')?.addEventListener('change', (e) => {
      draft.backupModel = e.target.value;
      draft.backupEffort = '';
      renderPop();
    });
    $('#acEffortSel')?.addEventListener('change', (e) => {
      draft.backupEffort = e.target.value;
    });
    $('#acPromptIn')?.addEventListener('input', (e) => {
      draft.prompt = e.target.value;
    });
    $('#acRoundsSel')?.addEventListener('change', (e) => {
      draft.maxRounds = Number(e.target.value) || 3;
    });
    $('#acAwakeChk')?.addEventListener('change', (e) => {
      draft.keepAwake = e.target.checked;
    });
    $('#acSaveBtn')?.addEventListener('click', async () => {
      const useBackup = draft.mode === 'smart' || draft.mode === 'handoff';
      if (draft.mode === 'handoff' && !draft.backupAgent) {
        toast(t('autoNeedBackup'), true);
        return;
      }
      closePopover();
      try {
        await invoke('save_auto_continue', {
          input: {
            id: S.currentId,
            enabled: true,
            mode: draft.mode,
            backupAgent: useBackup ? draft.backupAgent || null : null,
            backupModel: useBackup ? draft.backupModel || null : null,
            backupEffort: useBackup ? draft.backupEffort || null : null,
            prompt: draft.prompt || '',
            keepAwake: draft.keepAwake,
            maxRounds: draft.maxRounds,
          },
        });
        toast(t('autoSaved'));
        await Promise.all([refreshState(false), refreshDetail()]);
      } catch (err) {
        toast(friendlyError(err), true);
      }
    });
    $('#acOffBtn')?.addEventListener('click', async () => {
      closePopover();
      try {
        await invoke('clear_auto_continue', { id: S.currentId });
        toast(t('autoStopped'));
        await Promise.all([refreshState(false), refreshDetail()]);
      } catch (err) {
        toast(friendlyError(err), true);
      }
    });
  };

  renderPop();
}

async function openAddAgentPopover(anchorEl) {
  const d = S.detail;
  if (!d || !d.live) return;
  const initialRect = cloneRect(anchorEl?.getBoundingClientRect());
  const existing = new Set(d.isRoom ? (d.participants || []).map((p) => p.agent) : [d.agent]);
  const candidates = installedAgents().filter((a) => a.available && !existing.has(a.id));
  if (!candidates.length) { toast(t('unavailable'), true); return; }
  const first = candidates[0].id;
  await ensureModels(first);
  const renderPop = (agentId, modelId, effortVal) => {
    const opts = candidates.map((a) => `<option value="${esc(a.id)}"${a.id === agentId ? ' selected' : ''}>${esc(a.name)}</option>`).join('');
    const effHtml = effortOptionsHtml(agentId, modelId, effortVal);
    const html =
      `<div class="pop-head"><span>${esc(t('addAgent'))}</span></div>` +
      `<select class="sel" id="addAgSel">${opts}</select>` +
      `<select class="sel" id="addAgModel">${modelOptionsHtml(agentId, modelId)}</select>` +
      (effHtml ? `<select class="sel" id="addAgEffort">${effHtml}</select>` : '') +
      `<button class="btn primary sm" id="confirmAddAg" type="button">${IC.plus} ${esc(t('addAgent'))}</button>`;
    openPopover(anchorEl, html, 'add-agent', null, initialRect);
    $('#addAgSel')?.addEventListener('change', async (e) => {
      const next = e.target.value;
      await ensureModels(next);
      renderPop(next, '', '');
    });
    $('#addAgModel')?.addEventListener('change', (e) => {
      renderPop($('#addAgSel').value, e.target.value, '');
    });
    $('#confirmAddAg')?.addEventListener('click', async () => {
      const agent = $('#addAgSel').value;
      const model = $('#addAgModel')?.value || null;
      const effort = $('#addAgEffort')?.value || null;
      closePopover();
      try {
        if (d.isRoom) {
          await invoke('update_room_participant', { roomId: S.currentId, action: 'add', agent, model, effort, active: true, role: 'advisor' });
          await refreshDetail();
        } else {
          const res = await invoke('promote_to_room', { orcaId: S.currentId, agent, model, effort });
          await refreshSessions(false);
          await openChat(res.id, { force: true });
        }
      } catch (err) {
        toast(friendlyError(err), true);
      }
    });
  };
  renderPop(first, '', '');
}

function openRoomChainPopover(anchorEl) {
  const d = S.detail;
  if (!d || !d.isRoom) return;
  const initialRect = cloneRect(anchorEl?.getBoundingClientRect());
  const parts = d.participants || [];
  const lead = parts.find((p) => p.role === 'lead') || parts[0];
  if (!lead) return;
  const others = parts.filter((p) => p.agent !== lead.agent);

  const draft = {
    enabled: !!d.chainEnabled,
    deputies: (d.leaderChain || []).filter((id) => others.some((p) => p.agent === id)),
  };

  const renderPop = () => {
    const selectedSet = new Set(draft.deputies);
    const unselected = others.filter((p) => !selectedSet.has(p.agent));

    const depRows = draft.deputies
      .map((ag, idx) => {
        const p = others.find((x) => x.agent === ag);
        if (!p) return '';
        return (
          `<div class="chain-row">` +
            `<input type="checkbox" data-ch-tog="${esc(ag)}" checked>` +
            `<span class="chain-rank">#${idx + 2}</span>` +
            `<span class="chain-name">${esc(p.name)}</span>` +
            `<span class="chain-moves">` +
              `<button class="chain-move" data-ch-up="${idx}"${idx === 0 ? ' disabled' : ''} type="button">↑</button>` +
              `<button class="chain-move" data-ch-dn="${idx}"${idx === draft.deputies.length - 1 ? ' disabled' : ''} type="button">↓</button>` +
            `</span>` +
          `</div>`
        );
      })
      .join('');

    const offRows = unselected
      .map(
        (p) =>
          `<div class="chain-row dim">` +
            `<input type="checkbox" data-ch-tog="${esc(p.agent)}">` +
            `<span class="chain-rank">—</span>` +
            `<span class="chain-name">${esc(p.name)}</span>` +
          `</div>`
      )
      .join('');

    const html =
      `<div class="pop-head"><span>${esc(t('chainTitle'))}</span></div>` +
      `<label class="switch-row"><span>${esc(t('chainEnable'))}</span><input type="checkbox" id="chEnableChk"${draft.enabled ? ' checked' : ''}></label>` +
      `<div class="pop-sep"></div>` +
      `<div class="pop-field-lbl">${esc(t('chainFirstLead'))}</div>` +
      `<div class="chain-row lead-row"><span class="chain-rank">#1</span><span class="chain-name">${esc(lead.name)}</span><span class="role-tag lead">${esc(t('roleLead'))}</span></div>` +
      (others.length
        ? `<div class="pop-field-lbl">${esc(t('chainDeputies'))}</div>` +
          `<div class="chain-list">${depRows}${offRows}</div>`
        : '') +
      `<div class="pop-actions-row">` +
        `<button class="btn primary sm" id="chSaveBtn" type="button">${esc(t('save'))}</button>` +
      `</div>`;

    openPopover(anchorEl, html, 'room-chain', null, initialRect);

    $('#chEnableChk')?.addEventListener('change', (e) => {
      draft.enabled = e.target.checked;
      if (draft.enabled && !draft.deputies.length && others.length) {
        draft.deputies = [others[0].agent];
      }
      renderPop();
    });
    $$('#popover [data-ch-tog]').forEach((chk) => {
      chk.addEventListener('change', () => {
        const ag = chk.dataset.chTog;
        if (chk.checked) {
          if (!draft.deputies.includes(ag)) draft.deputies.push(ag);
          draft.enabled = true;
        } else {
          draft.deputies = draft.deputies.filter((x) => x !== ag);
        }
        renderPop();
      });
    });
    $$('#popover [data-ch-up]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const i = Number(btn.dataset.chUp);
        if (i > 0) {
          [draft.deputies[i - 1], draft.deputies[i]] = [draft.deputies[i], draft.deputies[i - 1]];
          renderPop();
        }
      });
    });
    $$('#popover [data-ch-dn]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const i = Number(btn.dataset.chDn);
        if (i < draft.deputies.length - 1) {
          [draft.deputies[i + 1], draft.deputies[i]] = [draft.deputies[i], draft.deputies[i + 1]];
          renderPop();
        }
      });
    });
    $('#chSaveBtn')?.addEventListener('click', async () => {
      closePopover();
      try {
        await invoke('set_room_chain', {
          roomId: S.currentId,
          enabled: draft.enabled,
          deputies: draft.deputies,
        });
        toast(t('chainSaved'));
        await refreshDetail();
      } catch (err) {
        toast(friendlyError(err), true);
      }
    });
  };

  renderPop();
}

async function openRoomAgentPopover(anchorEl, agentId) {
  const d = S.detail;
  if (!d || !d.isRoom) return;
  const p = (d.participants || []).find((x) => x.agent === agentId);
  if (!p) return;
  const initialRect = cloneRect(anchorEl?.getBoundingClientRect());
  await ensureModels(agentId);
  const renderPop = (modelId, effortVal) => {
    const effHtml = effortOptionsHtml(agentId, modelId, effortVal);
    const isTeam = (d.roomMode || 'parallel') === 'team';
    const canMakeLead = isTeam && p.role !== 'lead';
    const html =
      `<div class="pop-head"><span>${esc(p.name)}</span>${isTeam ? `<span class="chip">${esc(p.role === 'lead' ? t('roleLead') : t('roleAdvisor'))}</span>` : ''}</div>` +
      `<select class="sel" id="raModel">${modelOptionsHtml(agentId, modelId)}</select>` +
      (effHtml ? `<select class="sel" id="raEffort">${effHtml}</select>` : '') +
      `<div class="pop-actions">` +
      `<button class="btn primary sm" id="raSave" type="button">${esc(t('save'))}</button>` +
      (canMakeLead ? `<button class="btn sm" id="raLead" type="button">${esc(t('makeLead'))}</button>` : '') +
      ((d.participants || []).length > 1 ? `<button class="btn danger sm" id="raRemove" type="button">${IC.trash} ${esc(t('remove'))}</button>` : '') +
      `</div>`;
    openPopover(anchorEl, html, 'room-agent', agentId, initialRect);
    $('#raModel')?.addEventListener('change', (e) => renderPop(e.target.value, ''));
    $('#raSave')?.addEventListener('click', async () => {
      const model = $('#raModel')?.value || '';
      const effort = $('#raEffort')?.value || '';
      closePopover();
      await invoke('update_room_participant', { roomId: S.currentId, action: 'update', agent: agentId, model, effort, active: null, role: null });
      await refreshDetail();
    });
    $('#raLead')?.addEventListener('click', async () => {
      closePopover();
      await invoke('update_room_participant', { roomId: S.currentId, action: 'set_lead', agent: agentId, model: null, effort: null, active: true, role: 'lead' });
      await refreshDetail();
    });
    $('#raRemove')?.addEventListener('click', async () => {
      closePopover();
      await invoke('update_room_participant', { roomId: S.currentId, action: 'remove', agent: agentId, model: null, effort: null, active: null, role: null });
      await refreshDetail();
    });
  };
  renderPop(p.model || '', p.effort || '');
}

/* ==========================================================================
   Data Refreshers & Polling
   ========================================================================== */
async function refreshState(force) {
  if (S.busyState) {
    if (!force) return;
    let tries = 0;
    while (S.busyState && tries < 25) {
      await sleep(100);
      tries++;
    }
    if (S.busyState) return;
  }
  S.busyState = true;
  try {
    const st = await invoke('get_app_state', { force: !!force });
    S.state = st;
    if (st.prefs && !S.prefs) {
      S.prefs = st.prefs;
      S.theme = st.prefs.theme || 'dark';
      S.lang = st.prefs.lang || 'ar';
      applyChromeLocale();
    }
    renderRadar();
    renderEnginePill();
    renderApprovalBar();
    renderSidebar();
    if (S.mode === 'new') {
      const wasEmpty = !S.selectedAgents.length;
      ensureDefaultSelectedAgent();
      if (wasEmpty && S.selectedAgents.length) renderNewChat(true);
    }
  } catch {
    // keep last good state
  } finally {
    S.busyState = false;
  }
}

async function refreshSessions(force) {
  if (S.busySessions) return;
  S.busySessions = true;
  try {
    const res = await invoke('get_sessions', { force: !!force });
    S.sessions = res.items || [];
    renderSidebar();
  } catch {
    if (S.sessions === null) S.sessions = [];
  } finally {
    S.busySessions = false;
  }
}

async function refreshDetail() {
  if (S.busyDetail || S.mode !== 'chat' || !S.currentId) return;
  const id = S.currentId;
  S.busyDetail = true;
  try {
    const detail = await invoke('get_session_detail', { id });
    if (S.currentId !== id || S.mode !== 'chat') return;
    S.detail = detail;
    if (S.echo) {
      const present = (detail.items || []).some((x) => x.role === 'user' && String(x.text || '').trim() === S.echo.text);
      if (present || Date.now() - S.echo.at > 14000) S.echo = null;
    }
    const asstCount = (detail.items || []).filter((x) => x.role === 'assistant').length;
    if (asstCount > S.waitBaseline && !detail.working) S.waitUntil = 0;
    renderChatDetail(false);
  } catch {
    // ignore transient poll error
  } finally {
    S.busyDetail = false;
  }
}

function autosize(el, maxPx) {
  if (!el) return;
  el.style.height = 'auto';
  el.style.height = Math.min(el.scrollHeight, maxPx || 180) + 'px';
}

/* ==========================================================================
   Global Event Delegation
   ========================================================================== */
document.addEventListener('click', async (e) => {
  // Copy code block
  const copyBtn = e.target.closest('[data-copy]');
  if (copyBtn) {
    const code = copyBtn.closest('.code-block')?.querySelector('code');
    if (code && navigator.clipboard) {
      navigator.clipboard.writeText(code.textContent || '').then(() => {
        copyBtn.textContent = t('copied');
        setTimeout(() => { if (copyBtn.isConnected) copyBtn.textContent = t('copy'); }, 1400);
      });
    }
    return;
  }

  // Backdrop click closes popover
  if (e.target.id === 'popoverBackdrop') {
    closePopover();
    return;
  }

  // Approve / answer pending prompt
  const apBtn = e.target.closest('[data-approve-sid]');
  if (apBtn) {
    apBtn.disabled = true;
    try {
      const kind = apBtn.dataset.approveKind;
      if (kind === 'question') {
        await invoke('respond_question', {
          sessionId: apBtn.dataset.approveSid,
          itemId: apBtn.dataset.approveItem,
          revision: Number(apBtn.dataset.approveRev || 0),
          optionId: apBtn.dataset.approveOpt,
          answers: null,
          feedback: null,
        });
      } else {
        await invoke('respond_approval', {
          sessionId: apBtn.dataset.approveSid,
          itemId: apBtn.dataset.approveItem,
          revision: Number(apBtn.dataset.approveRev || 0),
          optionId: apBtn.dataset.approveOpt,
        });
      }
      toast(t('approvalSent'));
      await refreshState(true);
      await refreshDetail();
    } catch (err) {
      apBtn.disabled = false;
      toast(friendlyError(err), true);
    }
    return;
  }

  // Popover triggers
  const popBtn = e.target.closest('[data-pop]');
  if (popBtn) {
    e.stopPropagation();
    const kind = popBtn.dataset.pop;
    const samePop =
      S.popover &&
      S.popover.kind === kind &&
      (kind !== 'limit' || S.popover.data === popBtn.dataset.provider) &&
      (kind !== 'room-agent' || S.popover.data === popBtn.dataset.ragent);
    if (samePop) { closePopover(); return; }
    if (kind === 'limit') openLimitPopover(popBtn, popBtn.dataset.provider);
    else if (kind === 'engine') openEnginePopover(popBtn);
    else if (kind === 'settings') openSettingsPopover(popBtn);
    else if (kind === 'auto-continue') openAutoContinuePopover(popBtn);
    else if (kind === 'add-agent') openAddAgentPopover(popBtn);
    else if (kind === 'room-chain') openRoomChainPopover(popBtn);
    else if (kind === 'room-agent') openRoomAgentPopover(popBtn, popBtn.dataset.ragent);
    return;
  }

  // Hide/show provider from limit popover
  const togProv = e.target.closest('[data-toggle-provider]');
  if (togProv) {
    const pid = togProv.dataset.toggleProvider;
    const prefs = S.prefs || {};
    const hidden = new Set(prefs.hiddenProviders || []);
    const pinned = new Set(prefs.pinnedProviders || []);
    if (hidden.has(pid)) { hidden.delete(pid); pinned.add(pid); }
    else { hidden.add(pid); pinned.delete(pid); }
    closePopover();
    await persistPrefsPatch({ hiddenProviders: Array.from(hidden), pinnedProviders: Array.from(pinned) });
    await refreshState(false);
    return;
  }

  // Scope filters
  const scopeBtn = e.target.closest('#scopeFilters [data-scope]');
  if (scopeBtn) {
    S.scope = scopeBtn.dataset.scope;
    applyChromeLocale();
    renderSidebar();
    return;
  }

  // Open chat from sidebar or approval bar
  const openEl = e.target.closest('[data-open-id]');
  if (openEl) {
    openChat(openEl.dataset.openId);
    return;
  }

  // Room mode toggle on New Chat screen
  const nrm = e.target.closest('[data-new-room-mode]');
  if (nrm) {
    S.newRoomMode = nrm.dataset.newRoomMode;
    renderNewChat(true);
    return;
  }

  // Pick Lead role on New Chat screen
  const nlead = e.target.closest('[data-new-lead]');
  if (nlead) {
    const id = nlead.dataset.newLead;
    S.selectedAgents.forEach((x) => { x.role = x.agent === id ? 'lead' : 'advisor'; });
    renderNewChat(true);
    return;
  }

  // Multi-select agents on New Chat screen
  const agTog = e.target.closest('[data-toggle-agent]');
  if (agTog && !agTog.disabled) {
    const id = agTog.dataset.toggleAgent;
    const idx = S.selectedAgents.findIndex((x) => x.agent === id);
    if (idx >= 0) {
      if (S.selectedAgents.length > 1) {
        const wasLead = S.selectedAgents[idx].role === 'lead';
        S.selectedAgents.splice(idx, 1);
        if (wasLead && S.selectedAgents.length) S.selectedAgents[0].role = 'lead';
      }
    } else {
      const hasLead = S.selectedAgents.some((x) => x.role === 'lead');
      S.selectedAgents.push({ agent: id, model: '', effort: '', role: hasLead ? 'advisor' : 'lead' });
    }
    renderNewChat(true);
    return;
  }

  // Pick recent workspace folder
  const recBtn = e.target.closest('[data-pick-recent]');
  if (recBtn) {
    S.newWorkspace = recBtn.dataset.pickRecent;
    const wi = $('#workspaceInput');
    if (wi) wi.value = S.newWorkspace;
    return;
  }

  // Toggle active speaker in Room
  const spk = e.target.closest('[data-toggle-speaker]');
  if (spk && !e.target.closest('button')) {
    const agent = spk.dataset.toggleSpeaker;
    const p = (S.detail?.participants || []).find((x) => x.agent === agent);
    if (p) {
      if ((S.detail?.roomMode || 'parallel') === 'team' && p.role === 'lead') return;
      await invoke('update_room_participant', {
        roomId: S.currentId,
        action: 'update',
        agent,
        model: null,
        effort: null,
        active: !p.active,
        role: null,
      });
      await refreshDetail();
    }
    return;
  }

  // Cancel queued room message
  const delQ = e.target.closest('[data-cancel-queue]');
  if (delQ && S.currentId) {
    try {
      await invoke('cancel_queued_room_message', { roomId: S.currentId, msgId: delQ.dataset.cancelQueue });
      await refreshDetail();
    } catch (err) {
      toast(friendlyError(err), true);
    }
    return;
  }

  // Named actions
  const actEl = e.target.closest('[data-act]');
  if (!actEl) return;
  const act = actEl.dataset.act;

  if (act === 'toggle-theme') {
    S.theme = S.theme === 'dark' ? 'light' : 'dark';
    applyChromeLocale();
    persistPrefsPatch({ theme: S.theme });
  } else if (act === 'toggle-lang') {
    S.lang = S.lang === 'ar' ? 'en' : 'ar';
    applyChromeLocale();
    persistPrefsPatch({ lang: S.lang });
    renderRadar();
    renderEnginePill();
    renderApprovalBar();
    renderSidebar();
    if (S.mode === 'new') renderNewChat(true);
    else renderChatDetail(false);
  } else if (act === 'new-chat') {
    S.newPrompt = '';
    renderNewChat(false);
    setTimeout(() => $('#newPrompt')?.focus(), 20);
  } else if (act === 'browse-folder') {
    try {
      const picked = await invoke('pick_folder', { initial: S.newWorkspace || null });
      if (picked) {
        S.newWorkspace = picked;
        renderNewChat(true);
      }
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'start-chat') {
    startNewConversation();
  } else if (act === 'send') {
    sendActiveMessage();
  } else if (act === 'cancel-chat') {
    try {
      await invoke('cancel_chat', { id: S.currentId });
      S.waitUntil = 0;
      await refreshDetail();
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'reveal') {
    if (S.state?.orca?.mode === 'headless') {
      toast(t('headlessRevealNote'));
      return;
    }
    try {
      await invoke('reveal_in_orca', { id: S.currentId });
      toast(t('revealedOk'));
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'delete-room') {
    await invoke('delete_room', { roomId: S.currentId });
    await refreshSessions(false);
    renderNewChat(false);
  } else if (act === 'toggle-room-mode') {
    if (!S.detail || !S.detail.isRoom || (S.detail.workflow && (S.detail.workflow.active || S.detail.workflow.waitingReset))) return;
    const nextMode = (S.detail.roomMode || 'parallel') === 'team' ? 'parallel' : 'team';
    await invoke('set_room_mode', { roomId: S.currentId, mode: nextMode, autoExecute: null });
    await refreshDetail();
  } else if (act === 'toggle-room-auto') {
    if (!S.detail || !S.detail.isRoom) return;
    await invoke('set_room_mode', { roomId: S.currentId, mode: null, autoExecute: !S.detail.autoExecute });
    await refreshDetail();
  } else if (act === 'room-discuss') {
    if (!S.detail || !S.detail.isRoom) return;
    try {
      await invoke('room_discuss_round', { roomId: S.currentId });
      S.waitUntil = Date.now() + 18000;
      await refreshDetail();
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'room-execute') {
    if (!S.detail || !S.detail.isRoom) return;
    try {
      await invoke('room_execute_lead', { roomId: S.currentId });
      S.waitUntil = Date.now() + 18000;
      await refreshDetail();
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'refresh-limits') {
    const btn = $('#refreshLimitsBtn');
    if (btn) btn.classList.add('spinning');
    try {
      await refreshState(true);
      toast(t('limitsUpdated'));
    } finally {
      if (btn) btn.classList.remove('spinning');
    }
  } else if (act === 'cancel-handoff') {
    S.selAgent = S.detail ? S.detail.agent : null;
    renderChatDetail(false);
  } else if (act === 'clear-auto') {
    if (!S.currentId) return;
    try {
      await invoke('clear_auto_continue', { id: S.currentId });
      toast(t('autoStopped'));
      await Promise.all([refreshState(false), refreshDetail()]);
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'continue-archive') {
    const d = S.detail;
    S.newPrompt = (d && d.handoffPrompt) || '';
    if (d && d.workspacePath) S.newWorkspace = d.workspacePath;
    renderNewChat(false);
    setTimeout(() => $('#newPrompt')?.focus(), 20);
  } else if (act === 'retry-chat') {
    if (S.currentId) openChat(S.currentId, { force: true });
  } else if (act === 'start-headless' || act === 'start-desktop') {
    const mode = act === 'start-desktop' ? 'desktop' : 'headless';
    closePopover();
    try {
      await invoke('start_orca', { mode });
      persistPrefsPatch({ orcaPreferredMode: mode });
      for (let i = 0; i < 16; i++) {
        await sleep(1000);
        await refreshState(true);
        if (S.state?.orca?.running && S.state?.orca?.reachable) break;
      }
      await refreshSessions(true);
      if (S.mode === 'new') renderNewChat(true);
      toast(t('orcaStarted'));
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'stop-orca') {
    closePopover();
    await invoke('stop_orca');
    await refreshState(true);
    toast(t('orcaStopped'));
  } else if (act === 'repair-paths' || act === 'apply-lowram') {
    closePopover();
    try {
      await invoke('repair_and_optimize_orca', {
        repairPaths: act === 'repair-paths',
        applyLowRam: act === 'apply-lowram',
      });
      for (let i = 0; i < 12; i++) {
        await sleep(1000);
        await refreshState(true);
        if (S.state?.orca?.reachable) break;
      }
      await refreshSessions(true);
      toast(t('repairedOk'));
    } catch (err) {
      toast(friendlyError(err), true);
    }
  } else if (act === 'mic-toggle') {
    toggleHexDictation(actEl.dataset.target || 'chatInput');
  } else if (act === 'mic-cancel') {
    cancelHexDictation();
  } else if (act === 'refresh-all') {
    closePopover();
    S.modelCache = {};
    S.modelCacheAt = {};
    await Promise.all([refreshState(true), refreshSessions(true)]);
    if (S.mode === 'chat') {
      if (S.detail && S.detail.live && !S.detail.isRoom) {
        await ensureModels(S.selAgent || S.detail.agent, true);
      }
      await refreshDetail();
    } else if (S.mode === 'new') {
      await Promise.all(S.selectedAgents.map((sa) => ensureModels(sa.agent, true)));
      renderNewChat(true);
    }
  }
});

// Change events inside New Chat config rows and Settings popover
document.addEventListener('change', async (e) => {
  if (e.target.id === 'agentFilter') {
    S.agentFilter = e.target.value;
    renderSidebar();
    return;
  }
  if (e.target.dataset.newModel) {
    const aid = e.target.dataset.newModel;
    const sa = S.selectedAgents.find((x) => x.agent === aid);
    if (sa) {
      sa.model = e.target.value;
      sa.effort = '';
      renderNewChat(true);
    }
    return;
  }
  if (e.target.dataset.newEffort) {
    const aid = e.target.dataset.newEffort;
    const sa = S.selectedAgents.find((x) => x.agent === aid);
    if (sa) sa.effort = e.target.value;
    return;
  }
  if (e.target.id === 'prefTray') {
    persistPrefsPatch({ minimizeToTray: e.target.checked });
    return;
  }
  if (e.target.id === 'prefNotif') {
    persistPrefsPatch({ notifications: e.target.checked });
    return;
  }
  if (e.target.dataset.prefProvider) {
    const pid = e.target.dataset.prefProvider;
    const checked = e.target.checked;
    const prefs = S.prefs || {};
    const hidden = new Set(prefs.hiddenProviders || []);
    const pinned = new Set(prefs.pinnedProviders || []);
    if (checked) { hidden.delete(pid); pinned.add(pid); }
    else { hidden.add(pid); pinned.delete(pid); }
    await persistPrefsPatch({ hiddenProviders: Array.from(hidden), pinnedProviders: Array.from(pinned) });
    await refreshState(false);
  }
});

// Double-click chat title for clean inline rename (native desktop UX, no window.prompt)
document.addEventListener('dblclick', (e) => {
  const titleEl = e.target.closest('#chatTitle');
  if (!titleEl || !titleEl.dataset.editable || !S.currentId || titleEl.querySelector('input')) return;
  const orig = titleEl.textContent || '';
  const inp = document.createElement('input');
  inp.className = 'title-edit-input';
  inp.value = orig;
  titleEl.textContent = '';
  titleEl.appendChild(inp);
  inp.focus();
  inp.select();
  let done = false;
  const finish = async (commit) => {
    if (done) return;
    done = true;
    const val = inp.value.trim();
    titleEl.textContent = commit && val ? val : orig;
    if (commit && val && val !== orig) {
      try {
        await invoke('rename_chat', { id: S.currentId, title: val });
        await Promise.all([refreshDetail(), refreshSessions(false)]);
      } catch (err) {
        titleEl.textContent = orig;
        toast(friendlyError(err), true);
      }
    }
  };
  inp.addEventListener('keydown', (ke) => {
    if (ke.key === 'Enter') { ke.preventDefault(); finish(true); }
    else if (ke.key === 'Escape') { ke.preventDefault(); finish(false); }
  });
  inp.addEventListener('blur', () => finish(true));
});

$('#searchInput')?.addEventListener('input', (e) => {
  S.query = e.target.value || '';
  renderSidebar();
});

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    if (S.hex.state === 'recording') { cancelHexDictation(); return; }
    if (S.popover) closePopover();
  }
});

/* ==========================================================================
   Direct Hex Voice Dictation (Owner-scoped /dictations API, like OpenCode)
   ========================================================================== */
function fmtElapsed(ms) {
  const s = Math.max(0, Math.floor(ms / 1000));
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `${m}:${rem < 10 ? '0' : ''}${rem}`;
}

function micSlotHtml(targetId) {
  const h = S.hex;
  const mine = h.targetId === targetId;
  if (h.state === 'recording' && mine) {
    const ring = `${(2 + h.level * 5).toFixed(1)}px`;
    return (
      `<button class="mic-cancel" data-act="mic-cancel" title="${esc(t('micCancel'))}" type="button">${IC.x}</button>` +
      `<button class="mic-btn recording" style="--mic-ring:${ring}" data-act="mic-toggle" data-target="${esc(targetId)}" title="${esc(t('micStop'))}" type="button">` +
      `${IC.stop}<span>${esc(fmtElapsed(Date.now() - h.startedAt))}</span></button>`
    );
  }
  if (h.state === 'transcribing' && mine) {
    return (
      `<button class="mic-btn transcribing" disabled title="${esc(t('micTranscribing'))}" type="button">` +
      `<span class="spinner xs"></span></button>`
    );
  }
  const disabled = h.state !== 'idle' ? ' disabled' : '';
  return (
    `<button class="mic-btn" data-act="mic-toggle" data-target="${esc(targetId)}" title="${esc(t('micTitle'))}"${disabled} type="button">` +
    `${IC.mic}</button>`
  );
}

function refreshMicSlots() {
  $$('[data-mic-slot]').forEach((el) => {
    el.innerHTML = micSlotHtml(el.dataset.micSlot);
  });
}

function insertTranscriptIntoField(targetId, text) {
  const ta = document.getElementById(targetId);
  if (!ta) return;
  const cur = ta.value || '';
  const start = typeof ta.selectionStart === 'number' ? ta.selectionStart : cur.length;
  const end = typeof ta.selectionEnd === 'number' ? ta.selectionEnd : cur.length;
  const before = cur.slice(0, start);
  const after = cur.slice(end);
  const leadSpace = before && !/[\s\n]$/.test(before) ? ' ' : '';
  const trailSpace = after && !/^[\s\n]/.test(after) ? ' ' : '';
  const inserted = leadSpace + text + trailSpace;
  ta.value = before + inserted + after;
  const caret = before.length + inserted.length;
  ta.focus();
  try { ta.setSelectionRange(caret, caret); } catch {}
  if (targetId === 'newPrompt') {
    S.newPrompt = ta.value;
    autosize(ta, 240);
  } else {
    autosize(ta, 180);
    syncSendBtn();
  }
}

function clearHexTimer() {
  if (S.hex.timer) {
    clearInterval(S.hex.timer);
    S.hex.timer = null;
  }
}

async function toggleHexDictation(targetId) {
  if (S.hex.state === 'transcribing') return;
  if (S.hex.state === 'recording') {
    clearHexTimer();
    const tgt = S.hex.targetId || targetId;
    S.hex.state = 'transcribing';
    S.hex.level = 0;
    refreshMicSlots();
    try {
      const res = await invoke('hex_stop');
      S.hex.state = 'idle';
      S.hex.targetId = null;
      refreshMicSlots();
      const transcript = (res && res.transcript ? String(res.transcript) : '').trim();
      if (transcript) {
        insertTranscriptIntoField(tgt, transcript);
      } else {
        toast(t('errHexNoSpeech'), true);
      }
    } catch (err) {
      S.hex.state = 'idle';
      S.hex.targetId = null;
      refreshMicSlots();
      toast(friendlyError(err), true);
    }
    return;
  }

  // Start recording
  S.hex.state = 'recording';
  S.hex.targetId = targetId;
  S.hex.startedAt = Date.now();
  S.hex.level = 0;
  refreshMicSlots();
  try {
    await invoke('hex_start');
    clearHexTimer();
    S.hex.timer = setInterval(() => {
      if (S.hex.state === 'recording') refreshMicSlots();
    }, 500);
  } catch (err) {
    clearHexTimer();
    S.hex.state = 'idle';
    S.hex.targetId = null;
    refreshMicSlots();
    toast(friendlyError(err), true);
  }
}

async function cancelHexDictation() {
  clearHexTimer();
  S.hex.state = 'idle';
  S.hex.targetId = null;
  S.hex.level = 0;
  refreshMicSlots();
  try { await invoke('hex_cancel'); } catch {}
}

function wireHexEvents() {
  const ev = window.__TAURI__ && window.__TAURI__.event;
  if (!ev || !ev.listen) return;
  ev.listen('hex-level', (event) => {
    if (S.hex.state !== 'recording') return;
    const db = Number(event.payload && event.payload.rmsDb);
    const norm = isNaN(db) ? 0 : Math.max(0, Math.min(1, (db + 55) / 45));
    S.hex.level = norm;
    const btn = $('.mic-btn.recording');
    if (btn) btn.style.setProperty('--mic-ring', `${(2 + norm * 5).toFixed(1)}px`);
  });
  ev.listen('hex-lost', () => {
    if (S.hex.state === 'recording') {
      clearHexTimer();
      S.hex.state = 'idle';
      S.hex.targetId = null;
      refreshMicSlots();
      toast(t('errHexLost'), true);
    }
  });
  ev.listen('auto-continue-updated', () => {
    refreshState(false);
    if (S.mode === 'chat') refreshDetail();
  });
  ev.listen('room-updated', (event) => {
    refreshSessions(false);
    if (S.mode === 'chat' && (!event.payload?.roomId || event.payload.roomId === S.currentId)) {
      refreshDetail();
    }
  });
}

/* ---------- Polling Loop ---------- */
async function pollLoop() {
  let tick = 0;
  while (true) {
    await sleep(1200);
    tick++;
    if (document.hidden) continue;
    if (S.mode === 'chat' && S.currentId && S.detail && S.detail.live) {
      if (isDetailWorking() || tick % 4 === 0) refreshDetail();
    }
    if (tick % 6 === 0) refreshSessions(false);
    if (tick % 10 === 0) refreshState(false);
  }
}

/* ---------- Boot ---------- */
async function boot() {
  wireHexEvents();
  try {
    S.homePath = await invoke('get_home_path');
  } catch {
    S.homePath = '~';
  }
  applyChromeLocale();
  await Promise.all([refreshState(true), refreshSessions(true)]);
  const savedId = S.prefs && S.prefs.lastSessionId;
  if (savedId && (S.sessions || []).some((s) => s.id === savedId)) {
    openChat(savedId, { force: true });
  } else {
    renderNewChat(false);
  }
  pollLoop();
}

// Auto-resync dynamic OpenCode model visibility when switching back to Orca Control
window.addEventListener('focus', () => {
  for (const key of ['opencode2', 'opencode']) {
    if (S.modelCacheAt[key]) S.modelCacheAt[key] = 0;
  }
  if (S.mode === 'new' && S.selectedAgents.some((sa) => isDynamicModelAgent(sa.agent))) {
    renderNewChat(true);
  } else if (S.mode === 'chat' && S.detail && S.detail.live && !S.detail.isRoom) {
    const curA = S.selAgent || S.detail.agent;
    if (isDynamicModelAgent(curA)) {
      ensureModels(curA, false).then(() => {
        if (S.mode === 'chat') updateComposerControls();
      });
    }
  }
});

boot();
