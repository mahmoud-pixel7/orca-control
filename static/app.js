'use strict';

/* ============================================================
   Orca Control · local interface (no external libraries)
   ============================================================ */

const $ = (sel, root) => (root || document).querySelector(sel);
const $$ = (sel, root) => Array.from((root || document).querySelectorAll(sel));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const esc = (s) => String(s == null ? '' : s)
  .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

const IC = {
  plus: '<path d="M12 5v14M5 12h14"/>',
  refresh: '<path d="M20 11a8 8 0 0 0-14.5-4M4 4v4h4"/><path d="M4 13a8 8 0 0 0 14.5 4M20 20v-4h-4"/>',
  send: '<path d="M5 12h14M13 6l6 6-6 6"/>',
  external: '<path d="M14 4h6v6M20 4l-9 9M18 14v5a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h5"/>',
  lock: '<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>',
  swap: '<path d="M7 8h13l-3-3M17 16H4l3 3"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7v5l3.2 2"/>',
  alert: '<path d="M12 4l9 16H3L12 4z"/><path d="M12 10v4M12 17h.01"/>',
  check: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  x: '<path d="M6 6l12 12M18 6L6 18"/>',
  play: '<path d="M8 5l11 7-11 7V5z"/>',
  monitor: '<rect x="3" y="4" width="18" height="12" rx="2"/><path d="M8 20h8M12 16v4"/>',
  grid: '<rect x="4" y="4" width="7" height="7" rx="1.5"/><rect x="13" y="4" width="7" height="7" rx="1.5"/><rect x="4" y="13" width="7" height="7" rx="1.5"/><rect x="13" y="13" width="7" height="7" rx="1.5"/>',
  db: '<ellipse cx="12" cy="5" rx="7" ry="3"/><path d="M5 5v7c0 1.7 3.1 3 7 3s7-1.3 7-3V5M5 12v7c0 1.7 3.1 3 7 3s7-1.3 7-3v-7"/>',
  sliders: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2"/><circle cx="9" cy="17" r="2"/>'
};

function icon(name, size) {
  const s = size || 16;
  return '<svg width="' + s + '" height="' + s + '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + (IC[name] || '') + '</svg>';
}

const AGENT_NAMES = {
  codex: 'Codex', opencode2: 'OpenCode 2', opencode: 'OpenCode', claude: 'Claude',
  hermes: 'Hermes', antigravity: 'Antigravity', gemini: 'Gemini'
};
const AGENT_GLYPHS = {
  codex: 'CX', opencode2: 'O2', opencode: 'OC', claude: 'CL',
  hermes: 'HM', antigravity: 'AG', gemini: 'GM'
};
function agentName(id) { return AGENT_NAMES[id] || id || 'Agent'; }
function glyphHtml(agent, size, text) {
  return '<span class="glyph ' + (size || '') + '" data-agent="' + esc(agent) + '">' + esc(text || AGENT_GLYPHS[agent] || 'AI') + '</span>';
}

/* ---------- State ---------- */
const S = {
  view: localStorage.getItem('orca.view') || 'chats',
  sessions: null,
  sessionsMeta: {},
  filter: 'all',
  query: '',
  currentId: localStorage.getItem('orca.session') || null,
  mode: localStorage.getItem('orca.session') ? 'chat' : 'new',
  detail: null,
  selAgent: null,
  stagedNote: null,
  sending: false,
  sendingText: null,
  echo: null,
  waitForReply: null,
  freshAt: null,
  loadError: null,
  state: null,
  orca: {},
  newAgent: localStorage.getItem('orca.newAgent') || null,
  newPrompt: '',
  _sessionsBusy: false,
  _detailBusy: false,
  _stateBusy: false,
  _starting: false,
  _startingOrca: false,
  _lastCount: -1,
  _lastEcho: false,
  _newOrcaDown: null,
  _newAgentsSig: null
};
if (!['chats', 'limits', 'status'].includes(S.view)) S.view = 'chats';

/* ---------- Time and dates ---------- */
const FMT_CLOCK = new Intl.DateTimeFormat('en-US', { hour: 'numeric', minute: '2-digit' });
const FMT_DAY = new Intl.DateTimeFormat('en-US', { weekday: 'long' });
const FMT_DATE = new Intl.DateTimeFormat('en-US', { day: 'numeric', month: 'short' });
const FMT_DATETIME = new Intl.DateTimeFormat('en-US', { day: 'numeric', month: 'short', hour: 'numeric', minute: '2-digit' });

function fmtClock(ms) { try { return FMT_CLOCK.format(new Date(ms)); } catch (e) { return ''; } }
function fmtDateTime(ms) { try { return FMT_DATETIME.format(new Date(ms)); } catch (e) { return ''; } }

function relTime(ms) {
  if (!ms) return '';
  const diff = Date.now() - Number(ms);
  if (diff < 0) return fmtClock(ms);
  if (diff < 45000) return 'just now';
  if (diff < 3600000) return Math.max(1, Math.round(diff / 60000)) + 'm ago';
  if (diff < 86400000) return Math.round(diff / 3600000) + 'h ago';
  if (diff < 172800000) return 'yesterday';
  try { return FMT_DATE.format(new Date(Number(ms))); } catch (e) { return ''; }
}

function inText(ms) {
  let mins = Math.max(1, Math.round(ms / 60000));
  const d = Math.floor(mins / 1440); mins -= d * 1440;
  const h = Math.floor(mins / 60); mins -= h * 60;
  const parts = [];
  if (d) parts.push(d + 'd');
  if (h) parts.push(h + 'h');
  if (mins && parts.length < 2) parts.push(mins + 'm');
  return parts.slice(0, 2).join(' ') || 'less than a minute';
}

function fmtReset(ms) {
  if (!ms) return '';
  const d = new Date(Number(ms));
  const now = new Date();
  if (isNaN(d.getTime())) return '';
  const time = fmtClock(ms);
  let label;
  if (d.toDateString() === now.toDateString()) label = 'today ' + time;
  else if (new Date(now.getTime() + 86400000).toDateString() === d.toDateString()) label = 'tomorrow ' + time;
  else label = FMT_DAY.format(d) + ' ' + time;
  const diff = d.getTime() - now.getTime();
  if (diff > 0) label += ' · in ' + inText(diff);
  return label;
}

/* ---------- Simple, safe Markdown ---------- */
function inlineMd(raw) {
  let s = esc(raw);
  const codes = [];
  s = s.replace(/`([^`\n]+)`/g, (m, c) => { codes.push(c); return '\u0000C' + (codes.length - 1) + '\u0000'; });
  s = s.replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
  s = s.replace(/(^|[\s(])\*([^*\n]+)\*(?=[\s).,!?:;\u060C\u061B]|$)/g, '$1<em>$2</em>');
  s = s.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>');
  s = s.replace(/\u0000C(\d+)\u0000/g, (m, i) => '<code>' + codes[Number(i)] + '</code>');
  return s;
}

function codeBlockHtml(lang, code) {
  const l = esc((lang || '').split(/\s+/)[0] || 'code');
  return '<div class="code-block" dir="ltr"><div class="code-top"><span>' + l + '</span><button class="copy-btn" data-copy type="button">Copy</button></div><pre><code>' + esc(code) + '</code></pre></div>';
}

function mdToHtml(text) {
  const src = String(text == null ? '' : text).replace(/\r\n?/g, '\n');
  const lines = src.split('\n');
  const out = [];
  let textBuf = [];
  let inCode = false;
  let codeLang = '';
  let codeBuf = [];

  function flushText() {
    if (!textBuf.length) return;
    let html = '';
    let para = [];
    let listType = null;
    let listItems = [];
    let quote = [];

    function flushPara() {
      if (!para.length) return;
      html += '<p>' + para.map(inlineMd).join('<br>') + '</p>';
      para = [];
    }
    function flushList() {
      if (!listType) return;
      html += '<' + listType + '>' + listItems.map((li) => '<li>' + inlineMd(li) + '</li>').join('') + '</' + listType + '>';
      listType = null; listItems = [];
    }
    function flushQuote() {
      if (!quote.length) return;
      html += '<blockquote>' + quote.map(inlineMd).join('<br>') + '</blockquote>';
      quote = [];
    }
    for (const rawLine of textBuf) {
      const line = rawLine.replace(/\s+$/, '');
      const trimmed = line.trim();
      if (!trimmed) { flushPara(); flushList(); flushQuote(); continue; }
      const h = trimmed.match(/^(#{1,6})\s+(.*)$/);
      const ul = line.match(/^\s*[-*•]\s+(.*)$/);
      const ol = line.match(/^\s*\d+[.)]\s+(.*)$/);
      const q = line.match(/^\s*>\s?(.*)$/);
      if (h) { flushPara(); flushList(); flushQuote(); const lvl = Math.min(4, h[1].length + 1); html += '<h' + lvl + '>' + inlineMd(h[2]) + '</h' + lvl + '>'; }
      else if (ul) { flushPara(); flushQuote(); if (listType && listType !== 'ul') flushList(); listType = 'ul'; listItems.push(ul[1]); }
      else if (ol) { flushPara(); flushQuote(); if (listType && listType !== 'ol') flushList(); listType = 'ol'; listItems.push(ol[1]); }
      else if (q) { flushPara(); flushList(); quote.push(q[1]); }
      else {
        flushList(); flushQuote();
        para.push(trimmed);
      }
    }
    flushPara(); flushList(); flushQuote();
    out.push(html);
    textBuf = [];
  }

  for (const line of lines) {
    if (/^\s*```/.test(line)) {
      if (!inCode) { flushText(); inCode = true; codeLang = line.trim().slice(3).trim(); codeBuf = []; }
      else { out.push(codeBlockHtml(codeLang, codeBuf.join('\n'))); inCode = false; codeBuf = []; }
      continue;
    }
    if (inCode) codeBuf.push(line);
    else textBuf.push(line);
  }
  if (inCode) { out.push(codeBlockHtml(codeLang, codeBuf.join('\n'))); }
  flushText();
  return out.join('');
}

/* ---------- API ---------- */
async function api(path, options) {
  let res;
  try { res = await fetch(path, options); }
  catch (e) { throw new Error('Cannot reach the local server. Try opening the dashboard again.'); }
  let data = null;
  try { data = await res.json(); } catch (e) { data = null; }
  if (!res.ok || !data || data.ok === false) {
    throw new Error((data && data.error) || ('Server error (' + res.status + ')'));
  }
  return data;
}
function jsonPost(body) {
  return { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body || {}) };
}

/* ---------- Notifications ---------- */
function toast(msg, tone) {
  const box = $('#toasts');
  if (!box) return;
  const el = document.createElement('div');
  el.className = 'toast' + (tone === 'err' ? ' err' : '');
  el.textContent = msg;
  box.appendChild(el);
  setTimeout(() => { el.style.opacity = '0'; el.style.transition = 'opacity .25s'; setTimeout(() => el.remove(), 280); }, 4200);
}

/* ---------- Available agents ---------- */
const AGENT_ORDER = ['codex', 'opencode2', 'claude', 'hermes', 'antigravity', 'gemini', 'opencode'];
function installedAgents() {
  const rank = (id) => { const i = AGENT_ORDER.indexOf(id); return i === -1 ? 99 : i; };
  const list = ((S.state && S.state.agents) || []).map((a) => ({
    id: a.id, name: a.name || agentName(a.id), available: a.available !== false, note: a.note || '', default: !!a.default
  })).sort((a, b) => rank(a.id) - rank(b.id));
  if (list.length) return list;
  return [
    { id: 'codex', name: 'Codex', available: true, note: '', default: true },
    { id: 'opencode2', name: 'OpenCode 2', available: true, note: '', default: false },
    { id: 'hermes', name: 'Hermes', available: true, note: '', default: false }
  ];
}

/* ---------- Navigation and general UI ---------- */
function applyView() {
  const app = $('#app');
  app.dataset.view = S.view;
  $$('.rail-btn').forEach((b) => b.classList.toggle('active', b.dataset.view === S.view));
  $('#view-chats').hidden = S.view !== 'chats';
  $('#view-limits').hidden = S.view !== 'limits';
  $('#view-status').hidden = S.view !== 'status';
  if (S.view === 'limits') renderLimits();
  if (S.view === 'status') renderStatus();
}

function updateRail() {
  const dot = $('#railDot');
  const orb = $('#railOrca');
  if (!dot) return;
  const running = !!(S.orca && S.orca.running);
  dot.className = 'dot ' + (running ? 'ok' : 'bad');
  const title = running ? ('Orca is running · version ' + (S.orca.version || '—')) : 'Orca is not running — click to start';
  orb.title = title;
}

function switchView(view) {
  if (S.view === view) {
    if (view === 'limits' || view === 'status') refreshState(true);
    return;
  }
  S.view = view;
  localStorage.setItem('orca.view', view);
  applyView();
  if (view === 'chats') {
    refreshSessions(false);
    if (S.mode === 'chat' && S.currentId) refreshDetail();
    if (S.mode === 'new') syncNewChat();
  } else {
    renderLimits();
    renderStatus();
    refreshState(true);
  }
}

/* ---------- Chat list ---------- */
function sideItemHtml(it) {
  const active = S.mode === 'chat' && it.id === S.currentId;
  const working = it.source === 'orca' && it.state === 'working';
  const bits = ['<span>' + esc(agentName(it.agent)) + '</span>'];
  if (it.updatedAt) bits.push('<span>·</span><span>' + esc(relTime(it.updatedAt)) + '</span>');
  if (it.source !== 'orca') bits.push('<span>·</span><span>Archive</span>');
  else if (it.state === 'idle' && (it.agentsUsed || []).length === 1 && it.title === 'New chat') bits.push('<span>·</span><span>Ready</span>');
  const titleAttr = esc([it.title, it.workspace ? ('Workspace: ' + it.workspace) : ''].filter(Boolean).join(' — '));
  return '<button class="s-item' + (active ? ' active' : '') + (it.source !== 'orca' ? ' readonly' : '') + '" data-id="' + esc(it.id) + '" title="' + titleAttr + '" type="button">'
    + glyphHtml(it.agent)
    + '<span class="s-body"><span class="s-title" style="display:block">' + esc(it.title) + '</span>'
    + '<span class="s-meta">' + (working ? '<span class="work"><span class="pdot"></span>Working</span>' : '') + bits.join('') + '</span></span></button>';
}

function renderSidebar() {
  const listEl = $('#sideList');
  if (!listEl) return;
  const all = S.sessions || [];
  const orcaCount = all.filter((i) => i.source === 'orca').length;
  $('#fcAll').innerHTML = 'All <span class="cnt">' + all.length + '</span>';
  $('#fcOrca').innerHTML = 'Orca <span class="cnt">' + orcaCount + '</span>';
  $('#fcArchive').innerHTML = 'Archive <span class="cnt">' + (all.length - orcaCount) + '</span>';
  $$('.fchip').forEach((c) => c.classList.toggle('active', c.dataset.filter === S.filter));

  if (S.sessions === null) { listEl.innerHTML = '<div class="side-empty">Loading chats…</div>'; return; }

  const q = S.query.trim().toLowerCase();
  const visible = all.filter((it) => {
    if (S.filter === 'orca' && it.source !== 'orca') return false;
    if (S.filter === 'archive' && it.source === 'orca') return false;
    if (q) {
      const hay = [it.title, it.workspace, agentName(it.agent), it.lastMessage]
        .concat((it.agentsUsed || []).map(agentName)).join(' ').toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });
  const orca = visible.filter((i) => i.source === 'orca');
  const arch = visible.filter((i) => i.source !== 'orca');
  let html = '';
  if (S.filter !== 'archive') {
    html += '<div class="side-label"><span>Orca sessions</span><span>' + orca.length + '</span></div>';
    if (S.orca && S.orca.running === false) html += '<div class="side-note">Orca is not running — only saved sessions are shown.</div>';
    html += orca.length ? orca.map(sideItemHtml).join('') : '<div class="side-empty">' + (q ? 'No results in Orca sessions.' : 'No Orca sessions yet. Start a new chat.') + '</div>';
  }
  if (S.filter !== 'orca') {
    html += '<div class="side-label"><span>Agent archive — read-only</span><span>' + arch.length + '</span></div>';
    html += arch.length ? arch.map(sideItemHtml).join('') : '<div class="side-empty">' + (q ? 'No results in the archive.' : 'No saved chats.') + '</div>';
  }
  listEl.innerHTML = html;
}

async function refreshSessions(force) {
  if (S._sessionsBusy) return;
  S._sessionsBusy = true;
  try {
    const d = await api('/api/sessions' + (force ? '?force=1' : ''));
    S.sessions = d.items || [];
    S.sessionsMeta = { orcaError: d.orcaError, sources: d.sources || [] };
    renderSidebar();
  } catch (err) {
    if (!S.sessions) $('#sideList').innerHTML = '<div class="side-empty">' + esc(err.message) + '</div>';
  } finally {
    S._sessionsBusy = false;
  }
}

/* ============================================================
   Chat
   ============================================================ */

function isWorking() {
  const d = S.detail;
  if (!d || !d.live) return false;
  if (d.working) return true;
  if (S.waitForReply && Date.now() - S.waitForReply.at < 120000) return true;
  if (S.freshAt && Date.now() - S.freshAt < 12000 && !((d.items || []).length)) return true;
  return false;
}
function assistantCount() {
  return ((S.detail && S.detail.items) || []).filter((it) => it.role === 'assistant').length;
}

function buildChatSkeleton() {
  const pane = $('#chatPane');
  pane.innerHTML =
    '<header class="chat-head">' +
      '<div class="chat-title-wrap"><h1 class="chat-title" id="chatTitle">Opening chat…</h1><div class="chat-meta" id="chatMeta"></div></div>' +
      '<div class="chat-actions">' +
        '<span id="ctxChip" class="chip mono hidden"></span>' +
        '<button class="btn ghost sm hidden" id="revealBtn" data-act="reveal" type="button" title="Open this chat in the Orca app">' + icon('external', 14) + ' Open in Orca</button>' +
        '<button class="btn ghost sm hidden" id="archNewBtn" data-act="new-chat" type="button">' + icon('plus', 14) + ' New</button>' +
      '</div>' +
    '</header>' +
    '<div id="banners" class="hidden"></div>' +
    '<div class="messages" id="messages"><div class="msg-inner" id="msgInner"><div class="empty-chat"><div class="spinner"></div><p>Loading messages…</p></div></div></div>' +
    '<div class="composer-wrap" id="composerWrap" data-key=""><div class="composer-inner"></div></div>';
}

function renderDetailError(msg, orcaDown) {
  const down = !!orcaDown || !!(S.orca && S.orca.running === false);
  S.loadError = msg;
  const titleEl = $('#chatTitle');
  if (titleEl) titleEl.textContent = down ? 'Orca is not running' : 'Could not open the chat';
  const meta = $('#chatMeta'); if (meta) meta.innerHTML = '';
  const ctx = $('#ctxChip'); if (ctx) ctx.classList.add('hidden');
  const rev = $('#revealBtn'); if (rev) rev.classList.add('hidden');
  const arc = $('#archNewBtn'); if (arc) arc.classList.remove('hidden');
  const banners = $('#banners'); if (banners) { banners.innerHTML = ''; banners.classList.add('hidden'); }
  const inner = $('#msgInner');
  if (inner) {
    inner.innerHTML = '<div class="empty-chat"><div class="empty-logo">' + icon('alert', 26) + '</div><h2>' + (down ? 'Orca is not running right now' : 'Could not open this chat') + '</h2><p>' + esc(msg) + '</p>' +
      '<div class="empty-actions">' +
      (down ? '<button class="btn primary" data-act="start-orca" type="button">' + icon('play', 14) + ' Start Orca</button>' : '') +
      '<button class="btn' + (down ? ' ghost' : '') + '" data-act="retry" type="button">' + icon('refresh', 14) + ' Try again</button>' +
      '<button class="btn' + (down ? ' ghost' : 'primary') + '" data-act="new-chat" type="button">' + icon('plus', 14) + ' New chat</button></div></div>';
  }
  const cw = $('#composerWrap');
  if (cw) { cw.hidden = true; cw.innerHTML = ''; cw.dataset.key = ''; }
}

function openSession(id, opts) {
  opts = opts || {};
  if (!id) return;
  if (!opts.force && S.mode === 'chat' && S.currentId === id && S.detail && !S.loadError) return;
  S.mode = 'chat';
  S.currentId = id;
  S.detail = null;
  S.selAgent = null;
  S.waitForReply = null;
  S.echo = null;
  S.sendingText = null;
  S.sending = false;
  S.loadError = null;
  S.freshAt = null;
  S._lastCount = -1;
  S._lastEcho = false;
  localStorage.setItem('orca.session', id);
  buildChatSkeleton();
  renderSidebar();
  return (async () => {
    try {
      const d = await api('/api/session?id=' + encodeURIComponent(id));
      if (S.currentId !== id || S.mode !== 'chat') return;
      S.detail = d.session;
      S.selAgent = d.session.agent;
      if (opts.wait) {
        S.freshAt = Date.now();
        S.waitForReply = { count: 0, at: Date.now() };
      }
      renderDetail(true);
    } catch (err) {
      if (S.currentId !== id || S.mode !== 'chat') return;
      const down = /not running|runtime|connection/i.test(err.message || '');
      refreshState(true);
      renderDetailError(err.message, down);
    }
  })();
}

function renderHeader() {
  const d = S.detail;
  if (!d) return;
  const titleEl = $('#chatTitle');
  if (!titleEl) return;
  titleEl.textContent = d.title || 'Chat';
  titleEl.title = d.title || '';
  const parts = [];
  parts.push('<span class="chip">' + glyphHtml(d.agent, 'xs') + ' ' + esc(agentName(d.agent)) + '</span>');
  if ((d.agentsUsed || []).length > 1) {
    parts.push('<span class="chip">' + icon('swap', 12) + ' Agents: ' + esc(d.agentsUsed.map(agentName).join(', ')) + '</span>');
  }
  if (d.workspace) parts.push('<span>' + esc(d.workspace) + '</span>');
  if (d.updatedAt) parts.push('<span>' + esc(relTime(d.updatedAt)) + '</span>');
  if (d.live) {
    if (d.state === 'working') parts.push('<span class="st-work"><span class="pdot"></span>Working</span>');
    else if (d.state === 'error') parts.push('<span class="st-err">Last reply had a problem</span>');
    else parts.push('<span>Live session</span>');
  } else parts.push('<span>Read-only archive</span>');
  $('#chatMeta').innerHTML = parts.join('<span class="sep">·</span>');

  const ctx = $('#ctxChip');
  if (d.contextUsage && d.live) {
    ctx.classList.remove('hidden');
    ctx.textContent = 'Context ' + Math.round(d.contextUsage.percentage) + '%';
    ctx.title = 'Used ' + Number(d.contextUsage.usedTokens).toLocaleString('en-US') + ' of ' + Number(d.contextUsage.windowTokens).toLocaleString('en-US') + ' tokens';
  } else ctx.classList.add('hidden');
  $('#revealBtn').classList.toggle('hidden', !d.live);
  $('#archNewBtn').classList.toggle('hidden', !!d.live);
}

function refreshBanners() {
  const wrap = $('#banners');
  if (!wrap || !S.detail || S.mode !== 'chat') return;
  const d = S.detail;
  const out = [];
  const orcaDown = S.orca && S.orca.running === false;
  if (orcaDown) {
    out.push('<div class="banner amber">' + icon('alert', 15) + '<span class="grow">Orca is not running. Live sessions and sending need Orca to be running.</span><button class="btn sm" data-act="start-orca" type="button">' + icon('play', 13) + ' Start Orca</button></div>');
  }
  if (!d.live) {
    out.push('<div class="banner archive">' + icon('lock', 15) + '<div class="grow"><div>Read-only archive — a saved chat from ' + esc(agentName(d.agent)) + ', not a live session in Orca.</div>' +
      (d.note ? '<div class="banner-sub">' + esc(d.note) + '</div>' : '') +
      '</div><button class="btn sm" data-act="continue-new" type="button">' + icon('plus', 13) + ' Continue in a new session</button></div>');
  }
  if (d.live && S.selAgent && d.agent && S.selAgent !== d.agent) {
    out.push('<div class="banner amber">' + icon('swap', 15) + '<span class="grow">The next message will go to <strong>' + esc(agentName(S.selAgent)) + '</strong> — the switch happens inside the same chat. (Current: ' + esc(agentName(d.agent)) + ')</span><button class="btn ghost sm" data-act="cancel-stage" type="button">Cancel</button></div>');
  }
  wrap.innerHTML = out.join('');
  wrap.classList.toggle('hidden', !out.length);
}

function userBubbleHtml(text, pending) {
  return '<div class="msg user' + (pending ? ' pending' : '') + '"><div class="bubble md" dir="auto">' + mdToHtml(text) + '</div></div>';
}
function assistantBubbleHtml(it, agent) {
  const time = it.at ? '<time>' + esc(fmtClock(it.at)) + '</time>' : '';
  return '<div class="msg assistant"><div class="who">' + glyphHtml(agent, 'sm') + '<span>' + esc(agentName(agent)) + '</span>' + time + '</div>' +
    '<div class="md">' + mdToHtml(it.text) + '</div></div>';
}

function renderMessages(forceScroll) {
  const el = $('#messages');
  const inner = $('#msgInner');
  if (!el || !inner || !S.detail) return;
  const d = S.detail;
  const nearBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 140;
  const items = d.items || [];
  const count = items.length;
  const echoActive = !!(S.echo || S.sendingText);
  const countChanged = S._lastCount !== count || S._lastEcho !== echoActive || S._lastWorking !== isWorking();

  const html = [];
  let cur = (d.agentsUsed && d.agentsUsed[0]) || d.agent;
  for (const it of items) {
    if (it.type === 'message') {
      if (it.role === 'user') html.push(userBubbleHtml(it.text, false));
      else html.push(assistantBubbleHtml(it, cur));
    } else if (it.type === 'switch') {
      if (it.to) cur = it.to;
      html.push('<div class="switch">' + icon('swap', 13) + '<span>Switched from ' + esc(agentName(it.from)) + ' to ' + esc(agentName(it.to)) + '</span></div>');
    } else if (it.type === 'divider') {
      html.push('<div class="divider">' + esc(it.text) + '</div>');
    } else if (it.type === 'note') {
      html.push('<div class="msg-note' + (it.tone === 'error' ? ' err' : '') + '">' + esc(it.text) + '</div>');
    }
  }

  // Optimistic bubble for a message that is being sent or not yet returned by the history
  if (S.sendingText) {
    html.push(userBubbleHtml(S.sendingText, true));
  } else if (S.echo) {
    const present = items.some((it) => it.type === 'message' && it.role === 'user' && String(it.text || '').trim() === S.echo.text);
    if (!present) html.push(userBubbleHtml(S.echo.text, true));
  }

  const working = isWorking();
  if (working) {
    html.push('<div class="working-row"><span class="dots"><i></i><i></i><i></i></span><span>' + esc(agentName(d.agent)) + ' is working…</span></div>');
  }

  if (!html.length) {
    if (d.live) {
      inner.innerHTML = '<div class="empty-chat small"><div class="empty-logo"><img src="/static/icon-256.png" alt=""></div><p>This chat is still empty. Write the first message below and it will start right away.</p></div>';
    } else {
      inner.innerHTML = '<div class="empty-chat small"><div class="empty-logo">' + glyphHtml(d.agent, 'md') + '</div><h2>' + esc(d.title || 'Chat') + '</h2><p>' + esc(d.note || 'There is no content to show for this chat.') + '</p></div>';
    }
  } else {
    inner.innerHTML = html.join('');
  }
  S._lastCount = count;
  S._lastEcho = echoActive;
  S._lastWorking = working;

  if (forceScroll || nearBottom || countChanged) {
    requestAnimationFrame(() => { el.scrollTop = el.scrollHeight; });
  }
}

function autosize(el) {
  if (!el) return;
  el.style.height = 'auto';
  el.style.height = Math.min(el.scrollHeight, 190) + 'px';
}

function ensureComposer() {
  const wrap = $('#composerWrap');
  if (!wrap || !S.detail) return;
  const d = S.detail;
  if (!d.live) {
    wrap.hidden = true;
    wrap.innerHTML = '';
    wrap.dataset.key = 'archive|' + S.currentId;
    return;
  }
  wrap.hidden = false;
  const key = 'chat|' + S.currentId;
  if (wrap.dataset.key === key && $('#chatInput')) return;
  wrap.dataset.key = key;
  wrap.innerHTML =
    '<div class="composer-inner"><div class="composer-box">' +
      '<textarea id="chatInput" rows="1" placeholder="Type your message here…" spellcheck="false"></textarea>' +
      '<div class="composer-bar">' +
        '<div class="c-right">' +
          '<label class="agent-pick"><span>Agent</span><select id="agentSel" title="The agent that will receive the next message"></select></label>' +
          '<span class="hint" id="composerHint"></span>' +
        '</div>' +
        '<button class="btn primary" id="sendBtn" data-act="send" type="button">Send ' + icon('send', 15) + '</button>' +
      '</div>' +
    '</div></div>';
  S._lastCount = -1;
  S._lastEcho = false;
  const ta = $('#chatInput');
  ta.addEventListener('input', () => { autosize(ta); syncSendState(); });
  ta.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); sendMessage(); }
  });
  $('#agentSel').addEventListener('change', (e) => {
    S.selAgent = e.target.value;
    if (S.detail) renderDetail(false);
  });
}

function updateComposer() {
  const sel = $('#agentSel');
  const d = S.detail;
  if (!sel || !d) return;
  const list = installedAgents().map((a) => ({ id: a.id, name: a.name, available: a.available }));
  if (!list.some((a) => a.id === d.agent)) list.push({ id: d.agent, name: agentName(d.agent), available: true });
  const sig = JSON.stringify(list.map((a) => [a.id, a.available, a.name])) + '|' + d.agent;
  if (sel.dataset.sig !== sig) {
    sel.innerHTML = list.map((a) => '<option value="' + esc(a.id) + '"' + (a.available ? '' : ' disabled') + '>' + esc(a.name) + (a.available ? '' : ' — not ready') + '</option>').join('');
    sel.dataset.sig = sig;
  }
  const want = (S.selAgent && list.some((a) => a.id === S.selAgent && a.available)) ? S.selAgent : d.agent;
  if (sel.value !== want) sel.value = want;
  sel.disabled = !d.live || S.sending;
  const ta = $('#chatInput');
  if (!ta) return;
  ta.disabled = !d.live;
  ta.placeholder = d.live ? 'Type your message here…' : 'This chat is a read-only archive';
  syncSendState();
}

function syncSendState() {
  const ta = $('#chatInput');
  const btn = $('#sendBtn');
  const hint = $('#composerHint');
  const d = S.detail;
  if (!ta || !btn || !hint || !d || !d.live) return;
  if (S.sending) {
    btn.disabled = true;
    btn.textContent = 'Sending…';
    hint.textContent = '';
    return;
  }
  if (S.orca && S.orca.running === false) {
    btn.disabled = true;
    btn.textContent = 'Orca is not running';
    hint.textContent = 'Start Orca to send.';
    return;
  }
  if (isWorking()) {
    btn.disabled = true;
    btn.textContent = 'Agent is working…';
    hint.textContent = 'Waiting for the reply…';
    return;
  }
  btn.disabled = !ta.value.trim();
  btn.innerHTML = 'Send ' + icon('send', 15);
  if (S.selAgent && d.agent && S.selAgent !== d.agent) hint.textContent = 'Will switch to ' + agentName(S.selAgent);
  else if ((d.agentsUsed || []).length > 1) hint.textContent = 'Current agent: ' + agentName(d.agent);
  else hint.textContent = '';
}

function renderDetail(initial) {
  const d = S.detail;
  if (!d || S.mode !== 'chat') return;
  ensureComposer();
  renderHeader();
  refreshBanners();
  renderMessages(!!initial);
  updateComposer();
}

async function refreshDetail() {
  const id = S.currentId;
  if (!id || S.mode !== 'chat' || !S.detail || S._detailBusy) return;
  const wasWaiting = !!S.waitForReply;
  S._detailBusy = true;
  try {
    const d = await api('/api/session?id=' + encodeURIComponent(id));
    if (S.currentId !== id || S.mode !== 'chat') return;
    const wasEmpty = !S.detail;
    S.detail = d.session;
    S.loadError = null;
    const items = d.session.items || [];
    if (!S.selAgent) S.selAgent = d.session.agent;
    if (items.length) S.freshAt = null;
    if (S.echo) {
      const present = items.some((it) => it.type === 'message' && it.role === 'user' && String(it.text || '').trim() === S.echo.text);
      if (present || Date.now() - S.echo.at > 15000) S.echo = null;
    }
    if (S.waitForReply) {
      const cnt = items.filter((it) => it.role === 'assistant').length;
      const elapsed = Date.now() - S.waitForReply.at;
      if (cnt > S.waitForReply.count || d.session.state === 'error' || (!d.session.working && elapsed > 30000) || elapsed > 120000) S.waitForReply = null;
    }
    if (wasWaiting && !S.waitForReply) refreshSessions(false);
    if (wasEmpty) renderDetail(true);
    else renderDetail(false);
  } catch (err) {
    // If the session is still on screen, do not let a passing error break the view
  } finally {
    S._detailBusy = false;
  }
}

async function sendMessage() {
  const d = S.detail;
  if (!d || !d.live || S.sending) return;
  if (S.orca && S.orca.running === false) { toast('Orca is not running. Start it first from above.', 'err'); return; }
  if (isWorking()) return;
  const ta = $('#chatInput');
  if (!ta) return;
  const text = ta.value.trim();
  if (!text) return;
  if (text.length > 16000) { toast('The message is too long (limit 16000 characters).', 'err'); return; }
  const agent = S.selAgent || d.agent;
  const baseline = assistantCount();
  S.sending = true;
  S.sendingText = text;
  S.echo = null;
  ta.value = '';
  autosize(ta);
  syncSendState();
  renderMessages(false);
  try {
    await api('/api/sessions/send', jsonPost({ id: S.currentId, text: text, agent: agent }));
    S.sending = false;
    S.sendingText = null;
    S.echo = { text: text, at: Date.now() };
    S.waitForReply = { count: baseline, at: Date.now() };
    S.selAgent = agent;
    renderMessages(false);
    await refreshDetail();
    refreshSessions(false);
  } catch (err) {
    S.sending = false;
    S.sendingText = null;
    if (ta && !ta.value.trim()) { ta.value = text; autosize(ta); }
    toast(err.message || 'The message was not sent.', 'err');
  } finally {
    S.sending = false;
    S.sendingText = null;
    syncSendState();
    renderMessages(false);
  }
}

async function revealCurrent() {
  if (!S.currentId || !S.detail || !S.detail.live) return;
  try {
    await api('/api/orca/reveal', jsonPost({ id: S.currentId }));
    toast('The chat was opened in Orca.');
  } catch (err) { toast(err.message, 'err'); }
}

/* ---------- New chat ---------- */
function newAgentsSig() {
  return JSON.stringify(installedAgents().map((a) => [a.id, a.available, a.name, a.default]));
}

function renderNewChat() {
  S.mode = 'new';
  S.currentId = null;
  S.detail = null;
  S.loadError = null;
  S.sending = false;
  S.sendingText = null;
  S.echo = null;
  S.waitForReply = null;
  S.freshAt = null;
  localStorage.removeItem('orca.session');
  const agents = installedAgents();
  if (!S.newAgent || !agents.some((a) => a.id === S.newAgent && a.available)) {
    const pick = agents.find((a) => a.available && a.default) || agents.find((a) => a.available) || agents[0];
    S.newAgent = pick ? pick.id : 'codex';
  }
  const orcaDown = !!(S.orca && S.orca.running === false);
  S._newOrcaDown = orcaDown;
  S._newAgentsSig = newAgentsSig();
  const cards = agents.map((a) =>
    '<button type="button" class="agent-card' + (S.newAgent === a.id ? ' selected' : '') + '" data-new-agent="' + esc(a.id) + '"' + (a.available ? '' : ' disabled') + '>' +
      glyphHtml(a.id) +
      '<span><span class="an" style="display:block">' + esc(a.name) + '</span><span class="ad" style="display:block">' + (a.available ? (a.note ? esc(a.note) : 'Ready') : 'Not ready') + '</span></span>' +
    '</button>'
  ).join('');
  $('#chatPane').innerHTML =
    '<div class="new-chat"><div class="new-inner">' +
      '<div class="new-head"><h1>New chat</h1><p>Choose the agent that starts the chat. It opens inside Orca and stays live here, and you can switch to another agent in the same chat at any time.</p></div>' +
      (orcaDown ? '<div class="notice" id="newOrcaNotice">' + icon('alert', 15) + '<div class="grow">Orca is not running right now. Start it first to begin a new chat.</div><button class="btn sm" data-act="start-orca" type="button">' + icon('play', 13) + ' Start Orca</button></div>' : '<div class="notice hidden" id="newOrcaNotice">' + icon('alert', 15) + '<div class="grow">Orca is not running right now. Start it first to begin a new chat.</div><button class="btn sm" data-act="start-orca" type="button">' + icon('play', 13) + ' Start Orca</button></div>') +
      '<div><div class="field-label">Agent</div><div class="agent-grid" id="newAgents">' + cards + '</div></div>' +
      '<div><div class="field-label">First message</div><div class="new-box">' +
        '<textarea id="newPrompt" rows="5" placeholder="Write what you want to start with…" spellcheck="false">' + esc(S.newPrompt || '') + '</textarea>' +
        '<div class="new-bar"><span class="hint">Enter to send · Shift+Enter for a new line</span><button class="btn primary" id="startBtn" data-act="start-chat" type="button">Start chat ' + icon('send', 15) + '</button></div>' +
      '</div></div>' +
      '<div class="about-note" style="text-align:start;margin:0">The new session opens in the home folder (~) and also shows up in Orca.</div>' +
    '</div></div>';
  const ta = $('#newPrompt');
  if (ta) {
    autosize(ta);
    ta.addEventListener('input', () => { S.newPrompt = ta.value; autosize(ta); });
    ta.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); startNewChat(); }
    });
  }
  syncNewChat();
  renderSidebar();
}

function syncNewChat() {
  const btn = $('#startBtn');
  if (!btn) return;
  const orcaDown = !!(S.orca && S.orca.running === false);
  const notice = $('#newOrcaNotice');
  if (notice) notice.classList.toggle('hidden', !orcaDown);
  if (S._starting) { btn.disabled = true; btn.textContent = 'Opening chat…'; }
  else if (orcaDown) { btn.disabled = true; btn.textContent = 'Orca is not running'; }
  else { btn.disabled = false; btn.innerHTML = 'Start chat ' + icon('send', 15); }
}

async function startNewChat() {
  if (S._starting) return;
  const ta = $('#newPrompt');
  const prompt = ((ta ? ta.value : S.newPrompt) || '').trim();
  if (!prompt) { toast('Write a first message first.', 'err'); if (ta) ta.focus(); return; }
  if (S.orca && S.orca.running === false) { toast('Orca is not running. Start it first.', 'err'); return; }
  S._starting = true;
  syncNewChat();
  try {
    const r = await api('/api/sessions/new', jsonPost({ agent: S.newAgent, prompt: prompt }));
    S._starting = false;
    S.newPrompt = '';
    await refreshSessions(false);
    await openSession(r.id, { wait: true });
  } catch (err) {
    S._starting = false;
    syncNewChat();
    toast(err.message || 'The chat did not open.', 'err');
  }
}

/* ============================================================
   Limits
   ============================================================ */
const LIMIT_STATUS = {
  ok: ['Live', 'ok'],
  signin: ['Needs sign-in', 'warn'],
  'no-subscription': ['No Go subscription', ''],
  setup: ['Needs setup', 'warn'],
  unavailable: ['Unavailable', 'bad']
};

function windowHtml(label, w, live) {
  if (!w || w.usedPercent == null) {
    return '<div class="window"><div class="w-label">' + esc(label) + '</div><div class="w-value"><span class="w-pct">—</span></div><div class="w-sub">Data not available</div></div>';
  }
  const pct = Math.max(0, Math.min(100, Number(w.usedPercent) || 0));
  const shown = Number.isInteger(pct) ? String(pct) : pct.toFixed(1);
  const left = Math.max(0, 100 - pct);
  const leftShown = Number.isInteger(left) ? String(left) : left.toFixed(1);
  const barCls = !live ? 'stale' : (pct >= 85 ? 'hot' : pct >= 60 ? 'warm' : '');
  const reset = w.resetsAt ? '<div class="w-reset">' + icon('clock', 14) + '<span>Resets ' + esc(fmtReset(w.resetsAt)) + '</span></div>' : '';
  return '<div class="window"><div class="w-label">' + esc(label) + '</div>' +
    '<div class="w-value"><span class="w-pct">' + shown + '</span><span class="w-unit">%</span></div>' +
    '<div class="w-sub">of the limit used · ' + leftShown + '% left</div>' +
    '<div class="bar ' + barCls + '"><i style="width:' + pct + '%"></i></div>' + reset + '</div>';
}

function miniWindow(label, w, live) {
  if (!w || w.usedPercent == null) return '<div class="mini-win"><div class="mw-top"><span>' + esc(label) + '</span><b>—</b></div></div>';
  const pct = Math.max(0, Math.min(100, Number(w.usedPercent) || 0));
  const shown = Number.isInteger(pct) ? String(pct) : pct.toFixed(1);
  const barCls = !live ? 'stale' : (pct >= 85 ? 'hot' : pct >= 60 ? 'warm' : '');
  return '<div class="mini-win"><div class="mw-top"><span>' + esc(label) + '</span><b dir="ltr">' + shown + '%</b></div>' +
    '<div class="bar ' + barCls + '"><i style="width:' + pct + '%"></i></div>' +
    (w.resetsAt ? '<div class="mw-sub">Resets ' + esc(fmtReset(w.resetsAt)) + '</div>' : '') + '</div>';
}

function otherLimitCard(title, key, glyphAgent, glyphText) {
  const L = ((S.state && S.state.limits) || {})[key] || {};
  const st = LIMIT_STATUS[L.status] || ['Unknown', ''];
  let body = '';
  if (L.available && L.live) {
    body = '<div class="mini-wins">' + miniWindow('Last 5 hours', L.session, true) + miniWindow('Weekly limit', L.weekly, true) + '</div>'
      + (L.note ? '<div class="mini-note">' + esc(L.note) + '</div>' : '');
  } else {
    if (L.error) body += '<div class="mini-desc">' + esc(L.error) + '</div>';
    if (L.note) body += '<div class="mini-note">' + esc(L.note) + '</div>';
    if (!L.error && !L.note) body += '<div class="mini-note">No data available right now.</div>';
  }
  return '<section class="mini"><div class="mini-head">' + glyphHtml(glyphAgent, '', glyphText) + '<span class="an">' + esc(title) + '</span><span class="spacer"></span><span class="pill ' + st[1] + '">' + esc(st[0]) + '</span></div>'
    + body
    + (L.updatedAt ? '<div class="mini-foot">Last read: ' + esc(relTime(L.updatedAt)) + '</div>' : '') + '</section>';
}

function renderLimits() {
  const wrap = $('#limitsWrap');
  if (!wrap) return;
  if (!S.state) {
    wrap.innerHTML = '<div class="empty-chat"><div class="spinner"></div><p>Reading limits from Orca…</p></div>';
    return;
  }
  const st = S.state;
  const L = st.limits || {};
  const cx = L.codex || {};
  let hero = '';
  if (cx.available) {
    const live = !!cx.live;
    hero = '<section class="panel hero">' +
      '<div class="panel-head">' + glyphHtml('codex', 'md') + '<h3>Codex</h3>' +
        (cx.plan ? '<span class="pill">Plan ' + esc(cx.plan) + '</span>' : '') +
        '<span class="spacer"></span>' +
        (live ? '<span class="pill ok"><span class="pdot"></span>Live from Orca</span>' : '<span class="pill warn"><span class="pdot"></span>Last saved reading</span>') +
      '</div>' +
      (!live ? '<div class="notice">' + icon('alert', 15) + '<div>' + esc(cx.note || 'These numbers are saved, not a live reading.') + '</div></div>' : '') +
      '<div class="windows">' + windowHtml('Usage in the last 5 hours', cx.session, live) + windowHtml('Weekly limit', cx.weekly, live) + '</div>' +
      '<div class="hero-foot">' +
        '<span>' + icon('clock', 13) + ' ' + (cx.updatedAt ? 'Last updated: ' + esc(fmtDateTime(cx.updatedAt)) + ' (' + esc(relTime(cx.updatedAt)) + ')' : 'Update time not available') + '</span>' +
        '<span>Source: ' + (cx.source === 'orca' ? 'Orca · orca account list' : 'Codex files saved on this computer') + '</span>' +
      '</div></section>';
  } else {
    hero = '<section class="panel hero">' +
      '<div class="panel-head">' + glyphHtml('codex', 'md') + '<h3>Codex</h3><span class="spacer"></span><span class="pill bad"><span class="pdot"></span>Unavailable</span></div>' +
      '<div class="empty-panel"><div class="ep-title">Codex limits are not available right now</div><div class="ep-desc">' + esc(cx.error || 'Could not read the limits from Orca or from the saved files.') + '</div></div>' +
      (cx.note ? '<div class="notice">' + icon('alert', 15) + '<div>' + esc(cx.note) + '</div></div>' : '') +
      '</section>';
  }
  wrap.innerHTML =
    '<div class="view-head"><div><h1>Limits</h1><p>Real usage numbers from Orca. Any old reading is clearly marked as not live.</p></div>' +
    '<button class="btn sm" data-act="refresh-state" type="button">' + icon('refresh', 14) + ' Refresh</button></div>' +
    hero +
    '<div class="cards3">' +
      otherLimitCard('Claude', 'claude', 'claude', 'CL') +
      otherLimitCard('OpenCode Go', 'opencodeGo', 'opencode2', 'GO') +
      otherLimitCard('Antigravity', 'antigravity', 'antigravity', 'AG') +
    '</div>' +
    '<div class="foot-note">Last check: ' + esc(fmtClock(st.generatedAt)) + ' · Auto-refreshes every 15 seconds while you are on this screen.</div>';
}

/* ============================================================
   Status
   ============================================================ */
function settingBoolRow(label, val) {
  let v;
  if (val === null || val === undefined) v = '<span style="color:var(--mute)">—</span>';
  else if (val) v = '<span class="pill ok">On</span>';
  else v = '<span class="pill">Off</span>';
  return '<div class="kv"><span class="k">' + label + '</span><span class="v">' + v + '</span></div>';
}

function renderStatus() {
  const wrap = $('#statusWrap');
  if (!wrap) return;
  if (!S.state) {
    wrap.innerHTML = '<div class="empty-chat"><div class="spinner"></div><p>Reading Orca status…</p></div>';
    return;
  }
  const st = S.state;
  const o = st.orca || {};
  const agents = st.agents || [];
  const sources = st.sources || [];
  const set = st.settings || {};
  const agentsHtml = agents.length ? agents.map((a) =>
    '<div class="agent-row">' + glyphHtml(a.id) +
      '<div class="grow"><div class="an">' + esc(a.name) + (a.default ? '<span class="tag">Default</span>' : '') + '</div>' +
      '<div class="ad">' + (a.available ? 'Ready to use' : esc(a.note || 'Not ready')) + '</div></div>' +
      '<span class="pill ' + (a.available ? 'ok' : 'warn') + '">' + (a.available ? 'Ready' : 'Not ready') + '</span></div>'
  ).join('') : '<div class="empty-panel"><div class="ep-desc">No agents registered.</div></div>';

  const sourcesHtml = sources.length ? sources.map((s) =>
    '<div class="src-row"><span class="src-ic ' + (s.ok ? 'ok' : 'bad') + '">' + icon(s.ok ? 'check' : 'x', 13) + '</span>' +
    '<div class="grow"><div class="an">' + esc(s.name) + '</div><div class="ad">' + esc(s.detail || '') + '</div></div></div>'
  ).join('') : '<div class="empty-panel"><div class="ep-desc">No sources.</div></div>';

  const surf = set.defaultSurface ? esc(String(set.defaultSurface)) : '—';
  const settingsHtml =
    settingBoolRow('Auto-continue after the usage limit', set.ok ? set.autoContinue : null) +
    settingBoolRow('Keep the computer awake while agents work', set.ok ? set.keepAwake : null) +
    '<div class="kv"><span class="k">Default agent surface</span><span class="v">' + surf + '</span></div>' +
    (set.ok ? '' : '<div class="kv"><span class="k">Note</span><span class="v">' + esc(set.error || 'Could not read settings') + '</span></div>');

  wrap.innerHTML =
    '<div class="view-head"><div><h1>Status</h1><p>Orca connection, installed agents, data sources, and Orca settings.</p></div>' +
    '<button class="btn sm" data-act="refresh-state" type="button">' + icon('refresh', 14) + ' Refresh</button></div>' +
    '<div class="cols2">' +
      '<div>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('monitor', 17) + '<h3>Orca</h3><span class="spacer"></span>' +
            (o.running ? '<span class="pill ok"><span class="pdot"></span>Running</span>' : '<span class="pill bad"><span class="pdot"></span>Stopped</span>') + '</div>' +
          '<div class="kv"><span class="k">App</span><span class="v">' + (o.running ? 'Running' : 'Not running') + '</span></div>' +
          '<div class="kv"><span class="k">Runtime</span><span class="v">' + esc(o.state || '—') + (o.reachable ? ' · connected' : ' · not connected') + '</span></div>' +
          '<div class="kv"><span class="k">Version</span><span class="v mono">' + esc(o.version || '—') + '</span></div>' +
          '<div class="kv"><span class="k">PID</span><span class="v mono">' + esc(o.pid || '—') + '</span></div>' +
          (!o.running ? '<div class="panel-foot"><button class="btn primary sm" data-act="start-orca" type="button">' + icon('play', 13) + ' Start Orca</button>' +
            (o.error ? '<span class="hint" style="white-space:normal">' + esc(o.error) + '</span>' : '') + '</div>' : '') +
        '</section>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('grid', 17) + '<h3>Installed agents</h3><span class="spacer"></span><span class="chip mono">' + agents.length + '</span></div>' +
          agentsHtml +
        '</section>' +
      '</div>' +
      '<div>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('db', 17) + '<h3>Data sources</h3></div>' +
          sourcesHtml +
        '</section>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('sliders', 17) + '<h3>Orca settings</h3><span class="spacer"></span><span class="chip">Read-only</span></div>' +
          settingsHtml +
        '</section>' +
        '<div class="about-note">Orca Control · version ' + esc(st.version || '') + '<br>Local server on 127.0.0.1 only · no data leaves this computer.</div>' +
      '</div>' +
    '</div>';
}

/* ============================================================
   Overall state and startup
   ============================================================ */
async function refreshState(force) {
  if (S._stateBusy) return;
  S._stateBusy = true;
  try {
    const d = await api('/api/state' + (force ? '?force=1' : ''));
    S.state = d;
    S.orca = d.orca || {};
    updateRail();
    if (S.view === 'limits') renderLimits();
    if (S.view === 'status') renderStatus();
    if (S.mode === 'new' && S.view === 'chats') {
      const orcaDown = S.orca.running === false;
      if (orcaDown !== S._newOrcaDown || newAgentsSig() !== S._newAgentsSig) renderNewChat();
      else syncNewChat();
    } else if (S.mode === 'chat' && S.detail && S.view === 'chats') {
      refreshBanners();
      updateComposer();
      syncSendState();
    }
  } catch (err) {
    // Keep the last shown status
  } finally {
    S._stateBusy = false;
  }
}

async function startOrca(btn) {
  if (S._startingOrca) return;
  S._startingOrca = true;
  const orig = btn ? btn.innerHTML : '';
  if (btn) { btn.disabled = true; btn.textContent = 'Starting Orca…'; }
  try {
    await api('/api/orca/start', jsonPost({}));
    toast('Orca is starting… wait a few seconds.');
    let ok = false;
    for (let i = 0; i < 20; i++) {
      await sleep(1500);
      await refreshState(true);
      if (S.orca && S.orca.running && S.orca.reachable) { ok = true; break; }
    }
    if (ok) await sleep(1200);
    await refreshSessions(true);
    if (S.mode === 'chat' && S.currentId) {
      if (S.detail) refreshDetail();
      else openSession(S.currentId, { force: true });
    }
    if (S.mode === 'new') renderNewChat();
    toast(ok ? 'Orca is running and ready.' : 'Orca is still starting… try refreshing the status in a bit.', ok ? '' : 'err');
  } catch (err) {
    toast(err.message || 'Could not start Orca.', 'err');
  } finally {
    S._startingOrca = false;
    if (btn && btn.isConnected) { btn.disabled = false; btn.innerHTML = orig || 'Start Orca'; }
  }
}

/* ---------- Events ---------- */
document.addEventListener('click', (e) => {
  const copyBtn = e.target.closest('[data-copy]');
  if (copyBtn) {
    const block = copyBtn.closest('.code-block');
    const code = block ? block.querySelector('code') : null;
    if (code) {
      const text = code.textContent || '';
      const done = () => { copyBtn.textContent = 'Copied'; setTimeout(() => { if (copyBtn.isConnected) copyBtn.textContent = 'Copy'; }, 1600); };
      if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(done).catch(() => toast('Copying is not available.', 'err'));
      else toast('Copying is not available.', 'err');
    }
    return;
  }
  const viewBtn = e.target.closest('.rail-btn[data-view]');
  if (viewBtn) { switchView(viewBtn.dataset.view); return; }

  const fchip = e.target.closest('[data-filter]');
  if (fchip) { S.filter = fchip.dataset.filter; renderSidebar(); return; }

  const sItem = e.target.closest('.s-item[data-id]');
  if (sItem) { openSession(sItem.dataset.id); return; }

  const newAgentBtn = e.target.closest('[data-new-agent]');
  if (newAgentBtn && !newAgentBtn.disabled) {
    S.newAgent = newAgentBtn.dataset.newAgent;
    localStorage.setItem('orca.newAgent', S.newAgent);
    $$('[data-new-agent]').forEach((b) => b.classList.toggle('selected', b.dataset.newAgent === S.newAgent));
    return;
  }

  const actEl = e.target.closest('[data-act]');
  if (!actEl) return;
  const a = actEl.dataset.act;
  if (a === 'new-chat' || a === 'continue-new') {
    if (S.view !== 'chats') { S.view = 'chats'; localStorage.setItem('orca.view', 'chats'); applyView(); }
    S.newPrompt = '';
    renderNewChat();
    setTimeout(() => { const t = $('#newPrompt'); if (t) t.focus(); }, 30);
  } else if (a === 'start-chat') {
    startNewChat();
  } else if (a === 'send') {
    sendMessage();
  } else if (a === 'reveal') {
    revealCurrent();
  } else if (a === 'cancel-stage') {
    S.selAgent = S.detail ? S.detail.agent : null;
    if (S.detail) renderDetail(false);
  } else if (a === 'retry') {
    if (S.currentId) openSession(S.currentId, { force: true });
  } else if (a === 'refresh-state') {
    refreshState(true).then(() => toast('Data refreshed.'));
  } else if (a === 'start-orca') {
    startOrca(actEl);
  } else if (a === 'rail-orca') {
    if (S.orca && S.orca.running) switchView('status');
    else startOrca(actEl);
  }
});

const searchInput = $('#searchInput');
if (searchInput) {
  searchInput.addEventListener('input', () => { S.query = searchInput.value || ''; renderSidebar(); });
}

/* ---------- Heartbeat: the server stops when the window closes ---------- */
async function heartbeat() {
  try { await fetch('/api/heartbeat', { method: 'POST' }); } catch (e) { /* server is closed */ }
}
window.addEventListener('pagehide', () => {
  try { if (navigator.sendBeacon) navigator.sendBeacon('/api/bye'); } catch (e) { /* ignore */ }
});
document.addEventListener('visibilitychange', () => { if (!document.hidden) heartbeat(); });

/* ---------- Refresh loop ---------- */
async function tickLoop() {
  let tick = 0;
  while (true) {
    await sleep(1000);
    tick++;
    if (document.hidden) continue;
    try {
      if (S.view === 'chats') {
        if (tick % 5 === 0) refreshSessions(false);
        if (tick % 5 === 0) refreshState(false);
        if (S.mode === 'chat' && S.currentId && S.detail) {
          const fast = isWorking();
          if (fast || tick % 4 === 0) refreshDetail();
        }
      } else if (S.view === 'limits') {
        if (tick % 15 === 0) refreshState(true);
      } else if (S.view === 'status') {
        if (tick % 12 === 0) refreshState(false);
      }
    } catch (e) { /* ignore */ }
  }
}

/* ---------- Startup ---------- */
async function boot() {
  applyView();
  renderSidebar();
  if (S.mode === 'chat' && S.currentId) {
    buildChatSkeleton();
  } else {
    S.mode = 'new';
    renderNewChat();
  }
  heartbeat();
  setInterval(heartbeat, 8000);
  await Promise.all([refreshState(true), refreshSessions(true)]);
  if (S.mode === 'chat' && S.currentId) {
    openSession(S.currentId, { force: true });
  } else {
    S.mode = 'new';
    renderNewChat();
  }
  tickLoop();
}

boot();


