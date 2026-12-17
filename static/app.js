'use strict';

/* ============================================================
   أوركا — مركز التحكم · واجهة محلية (بدون أي مكتبات خارجية)
   ============================================================ */

const $ = (sel, root) => (root || document).querySelector(sel);
const $$ = (sel, root) => Array.from((root || document).querySelectorAll(sel));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const esc = (s) => String(s == null ? '' : s)
  .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

const IC = {
  plus: '<path d="M12 5v14M5 12h14"/>',
  refresh: '<path d="M20 11a8 8 0 0 0-14.5-4M4 4v4h4"/><path d="M4 13a8 8 0 0 0 14.5 4M20 20v-4h-4"/>',
  send: '<path d="M19 12H5M11 6l-6 6 6 6"/>',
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
function agentName(id) { return AGENT_NAMES[id] || id || 'وكيل'; }
function glyphHtml(agent, size, text) {
  return '<span class="glyph ' + (size || '') + '" data-agent="' + esc(agent) + '">' + esc(text || AGENT_GLYPHS[agent] || 'AI') + '</span>';
}

/* ---------- الحالة ---------- */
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

/* ---------- الوقت والتواريخ ---------- */
const FMT_CLOCK = new Intl.DateTimeFormat('ar-EG-u-nu-latn', { hour: 'numeric', minute: '2-digit' });
const FMT_DAY = new Intl.DateTimeFormat('ar-EG-u-nu-latn', { weekday: 'long' });
const FMT_DATE = new Intl.DateTimeFormat('ar-EG-u-nu-latn', { day: 'numeric', month: 'short' });
const FMT_DATETIME = new Intl.DateTimeFormat('ar-EG-u-nu-latn', { day: 'numeric', month: 'short', hour: 'numeric', minute: '2-digit' });

function fmtClock(ms) { try { return FMT_CLOCK.format(new Date(ms)); } catch (e) { return ''; } }
function fmtDateTime(ms) { try { return FMT_DATETIME.format(new Date(ms)); } catch (e) { return ''; } }

function relTime(ms) {
  if (!ms) return '';
  const diff = Date.now() - Number(ms);
  if (diff < 0) return fmtClock(ms);
  if (diff < 45000) return 'دلوقتي';
  if (diff < 3600000) return 'من ' + Math.max(1, Math.round(diff / 60000)) + ' د';
  if (diff < 86400000) return 'من ' + Math.round(diff / 3600000) + ' س';
  if (diff < 172800000) return 'امبارح';
  try { return FMT_DATE.format(new Date(Number(ms))); } catch (e) { return ''; }
}

function inText(ms) {
  let mins = Math.max(1, Math.round(ms / 60000));
  const d = Math.floor(mins / 1440); mins -= d * 1440;
  const h = Math.floor(mins / 60); mins -= h * 60;
  const parts = [];
  if (d) parts.push(d + ' يوم');
  if (h) parts.push(h + ' س');
  if (mins && parts.length < 2) parts.push(mins + ' د');
  return parts.slice(0, 2).join(' ') || 'أقل من دقيقة';
}

function fmtReset(ms) {
  if (!ms) return '';
  const d = new Date(Number(ms));
  const now = new Date();
  if (isNaN(d.getTime())) return '';
  const time = fmtClock(ms);
  let label;
  if (d.toDateString() === now.toDateString()) label = 'النهارده ' + time;
  else if (new Date(now.getTime() + 86400000).toDateString() === d.toDateString()) label = 'بكرة ' + time;
  else label = FMT_DAY.format(d) + ' ' + time;
  const diff = d.getTime() - now.getTime();
  if (diff > 0) label += ' · بعد ' + inText(diff);
  return label;
}

/* ---------- Markdown مبسط وآمن ---------- */
function inlineMd(raw) {
  let s = esc(raw);
  const codes = [];
  s = s.replace(/`([^`\n]+)`/g, (m, c) => { codes.push(c); return '\u0000C' + (codes.length - 1) + '\u0000'; });
  s = s.replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
  s = s.replace(/(^|[\s(])\*([^*\n]+)\*(?=[\s).,!?:;،؛]|$)/g, '$1<em>$2</em>');
  s = s.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>');
  s = s.replace(/\u0000C(\d+)\u0000/g, (m, i) => '<code>' + codes[Number(i)] + '</code>');
  return s;
}

function codeBlockHtml(lang, code) {
  const l = esc((lang || '').split(/\s+/)[0] || 'code');
  return '<div class="code-block" dir="ltr"><div class="code-top"><span>' + l + '</span><button class="copy-btn" data-copy type="button">نسخ</button></div><pre><code>' + esc(code) + '</code></pre></div>';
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
  catch (e) { throw new Error('مش قادر أوصل للخادم المحلي. جرّب تفتح اللوحة تاني.'); }
  let data = null;
  try { data = await res.json(); } catch (e) { data = null; }
  if (!res.ok || !data || data.ok === false) {
    throw new Error((data && data.error) || ('حصل خطأ في الخادم (' + res.status + ')'));
  }
  return data;
}
function jsonPost(body) {
  return { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body || {}) };
}

/* ---------- تنبيهات ---------- */
function toast(msg, tone) {
  const box = $('#toasts');
  if (!box) return;
  const el = document.createElement('div');
  el.className = 'toast' + (tone === 'err' ? ' err' : '');
  el.textContent = msg;
  box.appendChild(el);
  setTimeout(() => { el.style.opacity = '0'; el.style.transition = 'opacity .25s'; setTimeout(() => el.remove(), 280); }, 4200);
}

/* ---------- الوكلاء المتاحين ---------- */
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

/* ---------- التنقل والواجهة العامة ---------- */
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
  const title = running ? ('أوركا شغال · إصدار ' + (S.orca.version || '—')) : 'أوركا مش شغال — اضغط للتشغيل';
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

/* ---------- قائمة المحادثات ---------- */
function sideItemHtml(it) {
  const active = S.mode === 'chat' && it.id === S.currentId;
  const working = it.source === 'orca' && it.state === 'working';
  const bits = ['<span>' + esc(agentName(it.agent)) + '</span>'];
  if (it.updatedAt) bits.push('<span>·</span><span>' + esc(relTime(it.updatedAt)) + '</span>');
  if (it.source !== 'orca') bits.push('<span>·</span><span>أرشيف</span>');
  else if (it.state === 'idle' && (it.agentsUsed || []).length === 1 && it.title === 'محادثة جديدة') bits.push('<span>·</span><span>جاهزة</span>');
  const titleAttr = esc([it.title, it.workspace ? ('مساحة: ' + it.workspace) : ''].filter(Boolean).join(' — '));
  return '<button class="s-item' + (active ? ' active' : '') + (it.source !== 'orca' ? ' readonly' : '') + '" data-id="' + esc(it.id) + '" title="' + titleAttr + '" type="button">'
    + glyphHtml(it.agent)
    + '<span class="s-body"><span class="s-title" style="display:block">' + esc(it.title) + '</span>'
    + '<span class="s-meta">' + (working ? '<span class="work"><span class="pdot"></span>شغال</span>' : '') + bits.join('') + '</span></span></button>';
}

function renderSidebar() {
  const listEl = $('#sideList');
  if (!listEl) return;
  const all = S.sessions || [];
  const orcaCount = all.filter((i) => i.source === 'orca').length;
  $('#fcAll').innerHTML = 'الكل <span class="cnt">' + all.length + '</span>';
  $('#fcOrca').innerHTML = 'أوركا <span class="cnt">' + orcaCount + '</span>';
  $('#fcArchive').innerHTML = 'أرشيف <span class="cnt">' + (all.length - orcaCount) + '</span>';
  $$('.fchip').forEach((c) => c.classList.toggle('active', c.dataset.filter === S.filter));

  if (S.sessions === null) { listEl.innerHTML = '<div class="side-empty">بيحمّل المحادثات…</div>'; return; }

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
    html += '<div class="side-label"><span>جلسات أوركا</span><span>' + orca.length + '</span></div>';
    if (S.orca && S.orca.running === false) html += '<div class="side-note">أوركا مش شغال — الجلسات المحفوظة بس اللي ظاهرة.</div>';
    html += orca.length ? orca.map(sideItemHtml).join('') : '<div class="side-empty">' + (q ? 'مفيش نتائج في جلسات أوركا.' : 'مفيش جلسات في أوركا لسه. ابدأ محادثة جديدة.') + '</div>';
  }
  if (S.filter !== 'orca') {
    html += '<div class="side-label"><span>أرشيف الوكلاء — للقراءة</span><span>' + arch.length + '</span></div>';
    html += arch.length ? arch.map(sideItemHtml).join('') : '<div class="side-empty">' + (q ? 'مفيش نتائج في الأرشيف.' : 'مفيش محادثات محفوظة.') + '</div>';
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
   المحادثة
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
      '<div class="chat-title-wrap"><h1 class="chat-title" id="chatTitle">جاري فتح المحادثة…</h1><div class="chat-meta" id="chatMeta"></div></div>' +
      '<div class="chat-actions">' +
        '<span id="ctxChip" class="chip mono hidden"></span>' +
        '<button class="btn ghost sm hidden" id="revealBtn" data-act="reveal" type="button" title="افتح المحادثة جوه تطبيق أوركا">' + icon('external', 14) + ' فتح في أوركا</button>' +
        '<button class="btn ghost sm hidden" id="archNewBtn" data-act="new-chat" type="button">' + icon('plus', 14) + ' جديدة</button>' +
      '</div>' +
    '</header>' +
    '<div id="banners" class="hidden"></div>' +
    '<div class="messages" id="messages"><div class="msg-inner" id="msgInner"><div class="empty-chat"><div class="spinner"></div><p>بيحمّل الرسائل…</p></div></div></div>' +
    '<div class="composer-wrap" id="composerWrap" data-key=""><div class="composer-inner"></div></div>';
}

function renderDetailError(msg, orcaDown) {
  const down = !!orcaDown || !!(S.orca && S.orca.running === false);
  S.loadError = msg;
  const titleEl = $('#chatTitle');
  if (titleEl) titleEl.textContent = down ? 'أوركا مش شغال' : 'تعذر فتح المحادثة';
  const meta = $('#chatMeta'); if (meta) meta.innerHTML = '';
  const ctx = $('#ctxChip'); if (ctx) ctx.classList.add('hidden');
  const rev = $('#revealBtn'); if (rev) rev.classList.add('hidden');
  const arc = $('#archNewBtn'); if (arc) arc.classList.remove('hidden');
  const banners = $('#banners'); if (banners) { banners.innerHTML = ''; banners.classList.add('hidden'); }
  const inner = $('#msgInner');
  if (inner) {
    inner.innerHTML = '<div class="empty-chat"><div class="empty-logo">' + icon('alert', 26) + '</div><h2>' + (down ? 'أوركا مش شغال دلوقتي' : 'مش قادر أفتح المحادثة دي') + '</h2><p>' + esc(msg) + '</p>' +
      '<div class="empty-actions">' +
      (down ? '<button class="btn primary" data-act="start-orca" type="button">' + icon('play', 14) + ' شغّل أوركا</button>' : '') +
      '<button class="btn' + (down ? ' ghost' : '') + '" data-act="retry" type="button">' + icon('refresh', 14) + ' حاول تاني</button>' +
      '<button class="btn' + (down ? ' ghost' : 'primary') + '" data-act="new-chat" type="button">' + icon('plus', 14) + ' محادثة جديدة</button></div></div>';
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
      const down = /مش شغال|runtime|اتصال/.test(err.message || '');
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
  titleEl.textContent = d.title || 'محادثة';
  titleEl.title = d.title || '';
  const parts = [];
  parts.push('<span class="chip">' + glyphHtml(d.agent, 'xs') + ' ' + esc(agentName(d.agent)) + '</span>');
  if ((d.agentsUsed || []).length > 1) {
    parts.push('<span class="chip">' + icon('swap', 12) + ' وكلاء: ' + esc(d.agentsUsed.map(agentName).join('، ')) + '</span>');
  }
  if (d.workspace) parts.push('<span>' + esc(d.workspace) + '</span>');
  if (d.updatedAt) parts.push('<span>' + esc(relTime(d.updatedAt)) + '</span>');
  if (d.live) {
    if (d.state === 'working') parts.push('<span class="st-work"><span class="pdot"></span>شغال</span>');
    else if (d.state === 'error') parts.push('<span class="st-err">آخر رد فيه مشكلة</span>');
    else parts.push('<span>جلسة حية</span>');
  } else parts.push('<span>أرشيف للقراءة</span>');
  $('#chatMeta').innerHTML = parts.join('<span class="sep">·</span>');

  const ctx = $('#ctxChip');
  if (d.contextUsage && d.live) {
    ctx.classList.remove('hidden');
    ctx.textContent = 'السياق ' + Math.round(d.contextUsage.percentage) + '%';
    ctx.title = 'مستخدم ' + Number(d.contextUsage.usedTokens).toLocaleString('en-US') + ' من ' + Number(d.contextUsage.windowTokens).toLocaleString('en-US') + ' توكن';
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
    out.push('<div class="banner amber">' + icon('alert', 15) + '<span class="grow">أوركا مش شغال. الجلسات الحية والإرسال محتاجين أوركا يشتغل.</span><button class="btn sm" data-act="start-orca" type="button">' + icon('play', 13) + ' شغّل أوركا</button></div>');
  }
  if (!d.live) {
    out.push('<div class="banner archive">' + icon('lock', 15) + '<div class="grow"><div>أرشيف للقراءة فقط — محادثة محفوظة من ' + esc(agentName(d.agent)) + '، مش جلسة حية جوه أوركا.</div>' +
      (d.note ? '<div class="banner-sub">' + esc(d.note) + '</div>' : '') +
      '</div><button class="btn sm" data-act="continue-new" type="button">' + icon('plus', 13) + ' كمّل في جلسة جديدة</button></div>');
  }
  if (d.live && S.selAgent && d.agent && S.selAgent !== d.agent) {
    out.push('<div class="banner amber">' + icon('swap', 15) + '<span class="grow">الرسالة الجاية هتروح لـ <strong>' + esc(agentName(S.selAgent)) + '</strong> — التحويل هيتم جوه نفس المحادثة. (الحالي: ' + esc(agentName(d.agent)) + ')</span><button class="btn ghost sm" data-act="cancel-stage" type="button">إلغاء</button></div>');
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
      html.push('<div class="switch">' + icon('swap', 13) + '<span>تم التحويل من ' + esc(agentName(it.from)) + ' إلى ' + esc(agentName(it.to)) + '</span></div>');
    } else if (it.type === 'divider') {
      html.push('<div class="divider">' + esc(it.text) + '</div>');
    } else if (it.type === 'note') {
      html.push('<div class="msg-note' + (it.tone === 'error' ? ' err' : '') + '">' + esc(it.text) + '</div>');
    }
  }

  // فقاعة تفاؤلية للرسالة اللي بتتبعت أو لسه التاريخ مارجعهاش
  if (S.sendingText) {
    html.push(userBubbleHtml(S.sendingText, true));
  } else if (S.echo) {
    const present = items.some((it) => it.type === 'message' && it.role === 'user' && String(it.text || '').trim() === S.echo.text);
    if (!present) html.push(userBubbleHtml(S.echo.text, true));
  }

  const working = isWorking();
  if (working) {
    html.push('<div class="working-row"><span class="dots"><i></i><i></i><i></i></span><span>' + esc(agentName(d.agent)) + ' شغال…</span></div>');
  }

  if (!html.length) {
    if (d.live) {
      inner.innerHTML = '<div class="empty-chat small"><div class="empty-logo"><img src="/static/icon-256.png" alt=""></div><p>المحادثة لسه فاضية. اكتب أول رسالة تحت وهتبدأ فورًا.</p></div>';
    } else {
      inner.innerHTML = '<div class="empty-chat small"><div class="empty-logo">' + glyphHtml(d.agent, 'md') + '</div><h2>' + esc(d.title || 'محادثة') + '</h2><p>' + esc(d.note || 'مفيش محتوى معروض للمحادثة دي.') + '</p></div>';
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
      '<textarea id="chatInput" rows="1" placeholder="اكتب رسالتك هنا…" spellcheck="false"></textarea>' +
      '<div class="composer-bar">' +
        '<div class="c-right">' +
          '<label class="agent-pick"><span>الوكيل</span><select id="agentSel" title="الوكيل اللي هيستلم الرسالة الجاية"></select></label>' +
          '<span class="hint" id="composerHint"></span>' +
        '</div>' +
        '<button class="btn primary" id="sendBtn" data-act="send" type="button">إرسال ' + icon('send', 15) + '</button>' +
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
    sel.innerHTML = list.map((a) => '<option value="' + esc(a.id) + '"' + (a.available ? '' : ' disabled') + '>' + esc(a.name) + (a.available ? '' : ' — مش جاهز') + '</option>').join('');
    sel.dataset.sig = sig;
  }
  const want = (S.selAgent && list.some((a) => a.id === S.selAgent && a.available)) ? S.selAgent : d.agent;
  if (sel.value !== want) sel.value = want;
  sel.disabled = !d.live || S.sending;
  const ta = $('#chatInput');
  if (!ta) return;
  ta.disabled = !d.live;
  ta.placeholder = d.live ? 'اكتب رسالتك هنا…' : 'المحادثة دي أرشيف للقراءة فقط';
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
    btn.textContent = 'بيتبعت…';
    hint.textContent = '';
    return;
  }
  if (S.orca && S.orca.running === false) {
    btn.disabled = true;
    btn.textContent = 'أوركا مش شغال';
    hint.textContent = 'شغّل أوركا عشان تبعت.';
    return;
  }
  if (isWorking()) {
    btn.disabled = true;
    btn.textContent = 'الوكيل شغال…';
    hint.textContent = 'استنى الرد…';
    return;
  }
  btn.disabled = !ta.value.trim();
  btn.innerHTML = 'إرسال ' + icon('send', 15);
  if (S.selAgent && d.agent && S.selAgent !== d.agent) hint.textContent = 'هيتم التحويل لـ ' + agentName(S.selAgent);
  else if ((d.agentsUsed || []).length > 1) hint.textContent = 'الوكيل الحالي: ' + agentName(d.agent);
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
    // لو الجلسة لسه موجودة في الواجهة، منسيبش خطأ عابر يبوّظ الشاشة
  } finally {
    S._detailBusy = false;
  }
}

async function sendMessage() {
  const d = S.detail;
  if (!d || !d.live || S.sending) return;
  if (S.orca && S.orca.running === false) { toast('أوركا مش شغال. شغّله الأول من فوق.', 'err'); return; }
  if (isWorking()) return;
  const ta = $('#chatInput');
  if (!ta) return;
  const text = ta.value.trim();
  if (!text) return;
  if (text.length > 16000) { toast('الرسالة طويلة أوي (الحد 16000 حرف).', 'err'); return; }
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
    toast(err.message || 'الرسالة مابعتتش.', 'err');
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
    toast('المحادثة اتفتحت في أوركا.');
  } catch (err) { toast(err.message, 'err'); }
}

/* ---------- محادثة جديدة ---------- */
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
      '<span><span class="an" style="display:block">' + esc(a.name) + '</span><span class="ad" style="display:block">' + (a.available ? (a.note ? esc(a.note) : 'جاهز') : 'مش جاهز') + '</span></span>' +
    '</button>'
  ).join('');
  $('#chatPane').innerHTML =
    '<div class="new-chat"><div class="new-inner">' +
      '<div class="new-head"><h1>محادثة جديدة</h1><p>اختار الوكيل اللي يبدأ المحادثة. هتتفتح جوه أوركا وتفضل حية هنا، وتقدر تحوّل لوكيل تاني في نفس المحادثة في أي وقت.</p></div>' +
      (orcaDown ? '<div class="notice" id="newOrcaNotice">' + icon('alert', 15) + '<div class="grow">أوركا مش شغال دلوقتي. شغّله الأول عشان تبدأ محادثة جديدة.</div><button class="btn sm" data-act="start-orca" type="button">' + icon('play', 13) + ' شغّل أوركا</button></div>' : '<div class="notice hidden" id="newOrcaNotice">' + icon('alert', 15) + '<div class="grow">أوركا مش شغال دلوقتي. شغّله الأول عشان تبدأ محادثة جديدة.</div><button class="btn sm" data-act="start-orca" type="button">' + icon('play', 13) + ' شغّل أوركا</button></div>') +
      '<div><div class="field-label">الوكيل</div><div class="agent-grid" id="newAgents">' + cards + '</div></div>' +
      '<div><div class="field-label">أول رسالة</div><div class="new-box">' +
        '<textarea id="newPrompt" rows="5" placeholder="اكتب اللي عايز تبدأ بيه…" spellcheck="false">' + esc(S.newPrompt || '') + '</textarea>' +
        '<div class="new-bar"><span class="hint">Enter للإرسال · Shift+Enter لسطر جديد</span><button class="btn primary" id="startBtn" data-act="start-chat" type="button">ابدأ المحادثة ' + icon('send', 15) + '</button></div>' +
      '</div></div>' +
      '<div class="about-note" style="text-align:start;margin:0">الجلسة الجديدة بتتفتح على المجلد الرئيسي (~) وبتظهر كمان في أوركا.</div>' +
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
  if (S._starting) { btn.disabled = true; btn.textContent = 'بيفتح المحادثة…'; }
  else if (orcaDown) { btn.disabled = true; btn.textContent = 'أوركا مش شغال'; }
  else { btn.disabled = false; btn.innerHTML = 'ابدأ المحادثة ' + icon('send', 15); }
}

async function startNewChat() {
  if (S._starting) return;
  const ta = $('#newPrompt');
  const prompt = ((ta ? ta.value : S.newPrompt) || '').trim();
  if (!prompt) { toast('اكتب أول رسالة الأول.', 'err'); if (ta) ta.focus(); return; }
  if (S.orca && S.orca.running === false) { toast('أوركا مش شغال. شغّله الأول.', 'err'); return; }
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
    toast(err.message || 'المحادثة مفتحتش.', 'err');
  }
}

/* ============================================================
   الحدود
   ============================================================ */
const LIMIT_STATUS = {
  ok: ['مباشر', 'ok'],
  signin: ['محتاج تسجيل دخول', 'warn'],
  'no-subscription': ['مفيش اشتراك Go', ''],
  setup: ['محتاج إعداد', 'warn'],
  unavailable: ['غير متاحة', 'bad']
};

function windowHtml(label, w, live) {
  if (!w || w.usedPercent == null) {
    return '<div class="window"><div class="w-label">' + esc(label) + '</div><div class="w-value"><span class="w-pct">—</span></div><div class="w-sub">البيانات مش متاحة</div></div>';
  }
  const pct = Math.max(0, Math.min(100, Number(w.usedPercent) || 0));
  const shown = Number.isInteger(pct) ? String(pct) : pct.toFixed(1);
  const left = Math.max(0, 100 - pct);
  const leftShown = Number.isInteger(left) ? String(left) : left.toFixed(1);
  const barCls = !live ? 'stale' : (pct >= 85 ? 'hot' : pct >= 60 ? 'warm' : '');
  const reset = w.resetsAt ? '<div class="w-reset">' + icon('clock', 14) + '<span>يتجدد ' + esc(fmtReset(w.resetsAt)) + '</span></div>' : '';
  return '<div class="window"><div class="w-label">' + esc(label) + '</div>' +
    '<div class="w-value"><span class="w-pct">' + shown + '</span><span class="w-unit">%</span></div>' +
    '<div class="w-sub">مستخدم من الحد · فاضل ' + leftShown + '%</div>' +
    '<div class="bar ' + barCls + '"><i style="width:' + pct + '%"></i></div>' + reset + '</div>';
}

function miniWindow(label, w, live) {
  if (!w || w.usedPercent == null) return '<div class="mini-win"><div class="mw-top"><span>' + esc(label) + '</span><b>—</b></div></div>';
  const pct = Math.max(0, Math.min(100, Number(w.usedPercent) || 0));
  const shown = Number.isInteger(pct) ? String(pct) : pct.toFixed(1);
  const barCls = !live ? 'stale' : (pct >= 85 ? 'hot' : pct >= 60 ? 'warm' : '');
  return '<div class="mini-win"><div class="mw-top"><span>' + esc(label) + '</span><b dir="ltr">' + shown + '%</b></div>' +
    '<div class="bar ' + barCls + '"><i style="width:' + pct + '%"></i></div>' +
    (w.resetsAt ? '<div class="mw-sub">يتجدد ' + esc(fmtReset(w.resetsAt)) + '</div>' : '') + '</div>';
}

function otherLimitCard(title, key, glyphAgent, glyphText) {
  const L = ((S.state && S.state.limits) || {})[key] || {};
  const st = LIMIT_STATUS[L.status] || ['غير معروفة', ''];
  let body = '';
  if (L.available && L.live) {
    body = '<div class="mini-wins">' + miniWindow('آخر 5 ساعات', L.session, true) + miniWindow('الحد الأسبوعي', L.weekly, true) + '</div>'
      + (L.note ? '<div class="mini-note">' + esc(L.note) + '</div>' : '');
  } else {
    if (L.error) body += '<div class="mini-desc">' + esc(L.error) + '</div>';
    if (L.note) body += '<div class="mini-note">' + esc(L.note) + '</div>';
    if (!L.error && !L.note) body += '<div class="mini-note">مفيش بيانات متاحة دلوقتي.</div>';
  }
  return '<section class="mini"><div class="mini-head">' + glyphHtml(glyphAgent, '', glyphText) + '<span class="an">' + esc(title) + '</span><span class="spacer"></span><span class="pill ' + st[1] + '">' + esc(st[0]) + '</span></div>'
    + body
    + (L.updatedAt ? '<div class="mini-foot">آخر قراءة: ' + esc(relTime(L.updatedAt)) + '</div>' : '') + '</section>';
}

function renderLimits() {
  const wrap = $('#limitsWrap');
  if (!wrap) return;
  if (!S.state) {
    wrap.innerHTML = '<div class="empty-chat"><div class="spinner"></div><p>بيقرأ الحدود من أوركا…</p></div>';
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
        (cx.plan ? '<span class="pill">خطة ' + esc(cx.plan) + '</span>' : '') +
        '<span class="spacer"></span>' +
        (live ? '<span class="pill ok"><span class="pdot"></span>مباشر من أوركا</span>' : '<span class="pill warn"><span class="pdot"></span>آخر قراءة محفوظة</span>') +
      '</div>' +
      (!live ? '<div class="notice">' + icon('alert', 15) + '<div>' + esc(cx.note || 'الأرقام دي محفوظة مش قراءة مباشرة.') + '</div></div>' : '') +
      '<div class="windows">' + windowHtml('الاستخدام خلال آخر 5 ساعات', cx.session, live) + windowHtml('الحد الأسبوعي', cx.weekly, live) + '</div>' +
      '<div class="hero-foot">' +
        '<span>' + icon('clock', 13) + ' ' + (cx.updatedAt ? 'آخر تحديث: ' + esc(fmtDateTime(cx.updatedAt)) + ' (' + esc(relTime(cx.updatedAt)) + ')' : 'وقت التحديث مش متاح') + '</span>' +
        '<span>المصدر: ' + (cx.source === 'orca' ? 'أوركا · orca account list' : 'ملفات Codex المحفوظة على الجهاز') + '</span>' +
      '</div></section>';
  } else {
    hero = '<section class="panel hero">' +
      '<div class="panel-head">' + glyphHtml('codex', 'md') + '<h3>Codex</h3><span class="spacer"></span><span class="pill bad"><span class="pdot"></span>غير متاحة</span></div>' +
      '<div class="empty-panel"><div class="ep-title">حدود Codex مش متاحة دلوقتي</div><div class="ep-desc">' + esc(cx.error || 'مش قادر أقرأ الحدود من أوركا ولا من الملفات المحفوظة.') + '</div></div>' +
      (cx.note ? '<div class="notice">' + icon('alert', 15) + '<div>' + esc(cx.note) + '</div></div>' : '') +
      '</section>';
  }
  wrap.innerHTML =
    '<div class="view-head"><div><h1>الحدود</h1><p>أرقام الاستخدام الحقيقية من أوركا. أي قراءة قديمة بتتعلّم بوضوح إنها مش مباشرة.</p></div>' +
    '<button class="btn sm" data-act="refresh-state" type="button">' + icon('refresh', 14) + ' تحديث</button></div>' +
    hero +
    '<div class="cards3">' +
      otherLimitCard('Claude', 'claude', 'claude', 'CL') +
      otherLimitCard('OpenCode Go', 'opencodeGo', 'opencode2', 'GO') +
      otherLimitCard('Antigravity', 'antigravity', 'antigravity', 'AG') +
    '</div>' +
    '<div class="foot-note">آخر فحص: ' + esc(fmtClock(st.generatedAt)) + ' · التحديث التلقائي كل 15 ثانية وإنت في الشاشة دي.</div>';
}

/* ============================================================
   الحالة
   ============================================================ */
function settingBoolRow(label, val) {
  let v;
  if (val === null || val === undefined) v = '<span style="color:var(--mute)">—</span>';
  else if (val) v = '<span class="pill ok">مفعّل</span>';
  else v = '<span class="pill">مقفول</span>';
  return '<div class="kv"><span class="k">' + label + '</span><span class="v">' + v + '</span></div>';
}

function renderStatus() {
  const wrap = $('#statusWrap');
  if (!wrap) return;
  if (!S.state) {
    wrap.innerHTML = '<div class="empty-chat"><div class="spinner"></div><p>بيقرأ حالة أوركا…</p></div>';
    return;
  }
  const st = S.state;
  const o = st.orca || {};
  const agents = st.agents || [];
  const sources = st.sources || [];
  const set = st.settings || {};
  const agentsHtml = agents.length ? agents.map((a) =>
    '<div class="agent-row">' + glyphHtml(a.id) +
      '<div class="grow"><div class="an">' + esc(a.name) + (a.default ? '<span class="tag">افتراضي</span>' : '') + '</div>' +
      '<div class="ad">' + (a.available ? 'جاهز للاستخدام' : esc(a.note || 'مش جاهز')) + '</div></div>' +
      '<span class="pill ' + (a.available ? 'ok' : 'warn') + '">' + (a.available ? 'جاهز' : 'مش جاهز') + '</span></div>'
  ).join('') : '<div class="empty-panel"><div class="ep-desc">مفيش وكلاء متسجلين.</div></div>';

  const sourcesHtml = sources.length ? sources.map((s) =>
    '<div class="src-row"><span class="src-ic ' + (s.ok ? 'ok' : 'bad') + '">' + icon(s.ok ? 'check' : 'x', 13) + '</span>' +
    '<div class="grow"><div class="an">' + esc(s.name) + '</div><div class="ad">' + esc(s.detail || '') + '</div></div></div>'
  ).join('') : '<div class="empty-panel"><div class="ep-desc">مفيش مصادر.</div></div>';

  const surf = set.defaultSurface ? esc(String(set.defaultSurface)) : '—';
  const settingsHtml =
    settingBoolRow('الاستكمال التلقائي بعد حد الاستخدام', set.ok ? set.autoContinue : null) +
    settingBoolRow('إبقاء الجهاز صاحي أثناء شغل الوكلاء', set.ok ? set.keepAwake : null) +
    '<div class="kv"><span class="k">السطح الافتراضي للوكلاء</span><span class="v">' + surf + '</span></div>' +
    (set.ok ? '' : '<div class="kv"><span class="k">ملاحظة</span><span class="v">' + esc(set.error || 'تعذر قراءة الإعدادات') + '</span></div>');

  wrap.innerHTML =
    '<div class="view-head"><div><h1>الحالة</h1><p>اتصال أوركا، الوكلاء المثبتين، مصادر البيانات، وإعدادات أوركا.</p></div>' +
    '<button class="btn sm" data-act="refresh-state" type="button">' + icon('refresh', 14) + ' تحديث</button></div>' +
    '<div class="cols2">' +
      '<div>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('monitor', 17) + '<h3>أوركا</h3><span class="spacer"></span>' +
            (o.running ? '<span class="pill ok"><span class="pdot"></span>شغال</span>' : '<span class="pill bad"><span class="pdot"></span>مقفول</span>') + '</div>' +
          '<div class="kv"><span class="k">التطبيق</span><span class="v">' + (o.running ? 'شغال' : 'مش شغال') + '</span></div>' +
          '<div class="kv"><span class="k">الـ Runtime</span><span class="v">' + esc(o.state || '—') + (o.reachable ? ' · متصل' : ' · مش متصل') + '</span></div>' +
          '<div class="kv"><span class="k">الإصدار</span><span class="v mono">' + esc(o.version || '—') + '</span></div>' +
          '<div class="kv"><span class="k">PID</span><span class="v mono">' + esc(o.pid || '—') + '</span></div>' +
          (!o.running ? '<div class="panel-foot"><button class="btn primary sm" data-act="start-orca" type="button">' + icon('play', 13) + ' شغّل أوركا</button>' +
            (o.error ? '<span class="hint" style="white-space:normal">' + esc(o.error) + '</span>' : '') + '</div>' : '') +
        '</section>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('grid', 17) + '<h3>الوكلاء المثبتين</h3><span class="spacer"></span><span class="chip mono">' + agents.length + '</span></div>' +
          agentsHtml +
        '</section>' +
      '</div>' +
      '<div>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('db', 17) + '<h3>مصادر البيانات</h3></div>' +
          sourcesHtml +
        '</section>' +
        '<section class="panel">' +
          '<div class="panel-head">' + icon('sliders', 17) + '<h3>إعدادات أوركا</h3><span class="spacer"></span><span class="chip">للقراءة فقط</span></div>' +
          settingsHtml +
        '</section>' +
        '<div class="about-note">مركز تحكم أوركا · النسخة ' + esc(st.version || '') + '<br>خادم محلي على 127.0.0.1 فقط · مفيش أي بيانات بتطلع من الجهاز.</div>' +
      '</div>' +
    '</div>';
}

/* ============================================================
   الحالة العامة والتشغيل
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
    // نسيب آخر حالة معروضة
  } finally {
    S._stateBusy = false;
  }
}

async function startOrca(btn) {
  if (S._startingOrca) return;
  S._startingOrca = true;
  const orig = btn ? btn.innerHTML : '';
  if (btn) { btn.disabled = true; btn.textContent = 'بيشغّل أوركا…'; }
  try {
    await api('/api/orca/start', jsonPost({}));
    toast('أوركا بيتشغّل… استنى ثواني.');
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
    toast(ok ? 'أوركا اشتغل وجاهز.' : 'أوركا لسه بيشغّل… جرّب تحديث الحالة بعد شوية.', ok ? '' : 'err');
  } catch (err) {
    toast(err.message || 'مش قادر أشغّل أوركا.', 'err');
  } finally {
    S._startingOrca = false;
    if (btn && btn.isConnected) { btn.disabled = false; btn.innerHTML = orig || 'شغّل أوركا'; }
  }
}

/* ---------- الأحداث ---------- */
document.addEventListener('click', (e) => {
  const copyBtn = e.target.closest('[data-copy]');
  if (copyBtn) {
    const block = copyBtn.closest('.code-block');
    const code = block ? block.querySelector('code') : null;
    if (code) {
      const text = code.textContent || '';
      const done = () => { copyBtn.textContent = 'اتنسخ'; setTimeout(() => { if (copyBtn.isConnected) copyBtn.textContent = 'نسخ'; }, 1600); };
      if (navigator.clipboard && navigator.clipboard.writeText) navigator.clipboard.writeText(text).then(done).catch(() => toast('النسخ مش متاح.', 'err'));
      else toast('النسخ مش متاح.', 'err');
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
    refreshState(true).then(() => toast('اتحدّثت البيانات.'));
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

/* ---------- نبضة الحياة: الخادم بيقفل لما النافذة تتقفل ---------- */
async function heartbeat() {
  try { await fetch('/api/heartbeat', { method: 'POST' }); } catch (e) { /* الخادم مقفول */ }
}
window.addEventListener('pagehide', () => {
  try { if (navigator.sendBeacon) navigator.sendBeacon('/api/bye'); } catch (e) { /* تجاهل */ }
});
document.addEventListener('visibilitychange', () => { if (!document.hidden) heartbeat(); });

/* ---------- حلقة التحديث ---------- */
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
    } catch (e) { /* تجاهل */ }
  }
}

/* ---------- الإقلاع ---------- */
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


