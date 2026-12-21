'use strict';

/* Side column: conversations, limits, engine. Plus the bar for approvals waiting in other chats. */

const SCOPES = ['all', 'live', 'rooms', 'archive'];

function renderChrome() {
  document.documentElement.lang = S.lang;
  document.documentElement.dir = S.lang === 'ar' ? 'rtl' : 'ltr';
  document.documentElement.dataset.theme = S.theme;
  $('#brandName').textContent = t('brand');
  $('#searchIcon').innerHTML = IC.search;
  $('#searchInput').placeholder = t('search');
  $('#searchInput').setAttribute('aria-label', t('search'));
  $('#newChatBtn').innerHTML = `${IC.plus} ${esc(t('newChat'))}`;
  $('#newChatBtn').title = 'Ctrl+N';
  $('#themeBtn').innerHTML = S.theme === 'dark' ? IC.sun : IC.moon;
  $('#themeBtn').title = t(S.theme === 'dark' ? 'toLight' : 'toDark');
  $('#langBtn').textContent = S.lang === 'ar' ? 'EN' : 'ع';
  $('#langBtn').title = S.lang === 'ar' ? 'English' : 'العربية';
  paint(
    $('#scopeFilters'),
    SCOPES.map((s) => `<button data-scope="${s}" data-focus="scope-${s}" aria-pressed="${S.scope === s}" type="button">${esc(t('scope_' + s))}</button>`).join('')
  );
}

/* ---------- Conversations ---------- */
const isRoomRow = (it) => it.source === 'room';
const isLiveRow = (it) => it.source === 'orca' || it.source === 'room';
const rowAgents = (it) => (it.agentsUsed && it.agentsUsed.length ? it.agentsUsed : [it.agent]);

function visibleRows() {
  const q = S.query.trim().toLowerCase();
  return (S.sessions || []).filter((it) => {
    if (S.scope === 'live' && !isLiveRow(it)) return false;
    if (S.scope === 'rooms' && !isRoomRow(it)) return false;
    if (S.scope === 'archive' && isLiveRow(it)) return false;
    if (S.agentFilter !== 'all' && !rowAgents(it).includes(S.agentFilter)) return false;
    return !q || [it.title, it.workspace, it.agentName, it.lastMessage].some((v) => String(v || '').toLowerCase().includes(q));
  });
}

/** What a conversation needs or is doing: [group, css class, text]. */
function rowState(it, asking) {
  const rule = it.sessionId && S.state && S.state.autoContinue ? S.state.autoContinue[it.sessionId] : null;
  if (asking.has(it.id) || it.state === 'waiting') return ['needsYou', 'need', t('waitingYou')];
  if (it.state === 'working') return ['workingNow', '', t(it.workflowStage ? 'stage_' + it.workflowStage : 'working')];
  if (it.state === 'waiting_reset') return ['', 'need', t('resumesAt', fmtClock(it.resumeAt))];
  if (rule && rule.enabled && rule.status === 'waiting_reset') return ['', 'need', t('resumesAt', fmtClock(rule.resumeAt))];
  if (it.state === 'limit') return ['', 'fail', t('limitReached')];
  if (it.state === 'error') return ['', 'fail', t('stoppedEarly')];
  return ['', '', ''];
}

function renderSidebar() {
  const agents = new Map(installedAgents().map((a) => [a.id, a.name]));
  for (const it of S.sessions || []) rowAgents(it).forEach((id) => id && !agents.has(id) && agents.set(id, agentName(id)));
  const filter = $('#agentFilter');
  filter.setAttribute('aria-label', t('allAgents'));
  paint(filter, option('all', t('allAgents')) + [...agents].map(([id, name]) => option(id, name)).join(''));
  filter.value = S.agentFilter;

  const list = $('#sideList');
  if (S.sessions === null) {
    paint(list, `<div class="side-empty">${esc(t('loading'))}</div>`);
    return;
  }
  const rows = visibleRows();
  if (!rows.length) {
    paint(list, `<div class="side-empty">${esc(t(S.query ? 'noMatches' : 'emptyList'))}</div>`);
    return;
  }
  const asking = new Set(((S.state && S.state.pendingPrompts) || []).map((p) => p.id));
  const groups = new Map(['needsYou', 'workingNow', 'today', 'yesterday', 'thisWeek', 'older'].map((g) => [g, []]));
  const shown = rows.slice(0, S.listLimit || 150);
  for (const it of shown) {
    const [group, cls, text] = rowState(it, asking);
    const who = rowAgents(it).slice(0, 3);
    const marks = it.isRoom ? who.map((id) => mark(id, 's')).join('') : mark(it.agent);
    const folder = it.workspace && it.workspace !== '~' ? it.workspace : '';
    const sub = text ? `<span class="${cls}">${esc(text)}</span>` : `<bdi dir="ltr">${esc(folder || it.agentName || agentName(it.agent))}</bdi>`;
    groups.get(group || dayGroup(it.updatedAt || 0)).push(
      `<button class="chat-row" data-open-id="${esc(it.id)}" aria-current="${S.mode === 'chat' && it.id === S.currentId}" title="${esc(it.title || '')}" type="button">` +
        `<span class="marks">${marks}</span><span><b class="any">${esc(it.title || t('newChat'))}</b><small>${sub}</small></span>` +
        `<small>${group === 'workingNow' ? '<span class="dot busy"></span>' : group ? '<span class="dot warn"></span>' : esc(relTime(it.updatedAt))}</small></button>`
    );
  }
  let html = '';
  for (const [name, items] of groups) if (items.length) html += `<div class="side-group">${esc(t(name))}</div>${items.join('')}`;
  if (rows.length > shown.length) html += `<button class="btn quiet sm" data-act="more-rows" type="button">${esc(t('showMore', rows.length - shown.length))}</button>`;
  paint(list, html);
}

/* ---------- Limits ---------- */
const PROVIDER_AGENT = { opencodeGo: 'opencode' };

function providerLeft(p) {
  if (!p.available) return null;
  const used = [p.session, p.weekly, ...(p.buckets || []).map((b) => b.window)].filter((w) => w && w.usedPercent != null);
  return used.length ? Math.max(0, Math.round(100 - Math.max(...used.map((w) => Number(w.usedPercent))))) : null;
}

const STATUS_KEYS = { ok: 'live', stale: 'stale', fetching: 'fetching', signin: 'signin', no_subscription: 'noSub', cli_missing: 'cliMissing', orca_down: 'orcaDown' };
const limitStatus = (code) => t(STATUS_KEYS[code] || 'unavailable');

function renderLimits() {
  const all = (S.state && S.state.limits && S.state.limits.providers) || [];
  const shown = all.filter((p) => p.visible);
  const busy = $('#limits')._busy;
  paint(
    $('#limits'),
    `<header><span>${esc(t('limitsLeft'))}</span><button class="icon-btn" data-act="refresh-limits" data-focus="refresh-limits" title="${esc(t('refreshLimits'))}" aria-label="${esc(t('refreshLimits'))}"${busy ? ' disabled' : ''} type="button">${busy ? '<span class="spin s"></span>' : IC.refresh}</button></header>` +
      shown
        .map((p) => {
          const left = providerLeft(p);
          const lvl = levelOf(left);
          return (
            `<button class="limit-row" data-pop="limit" data-arg="${esc(p.id)}" data-focus="lim-${esc(p.id)}" type="button">` +
            `<span>${esc(p.name)}</span>` +
            (left == null
              ? `<span class="hint">${esc(limitStatus(p.status))}</span>`
              : `<span class="meter ${lvl}"><i style="width:${left}%"></i></span><em class="${lvl}">${left}%</em>`) +
            '</button>'
          );
        })
        .join('')
  );
  $('#limits').hidden = !shown.length;
}

/* ---------- Engine ---------- */
function renderFoot() {
  const o = (S.state && S.state.orca) || {};
  const stale = ((S.state && S.state.diagnostics) || {}).staleCount > 0;
  const opening = !o.running && orcaStarting();
  const mode = !S.state ? 'loading' : opening ? 'orcaOpening' : !o.running ? 'engineStopped' : o.mode === 'desktop' ? 'engineDesktop' : 'engineHeadless';
  const cls = !S.state || opening ? '' : !o.running ? 'bad' : stale || o.reachable === false ? 'warn' : 'ok';
  paint(
    $('#sideFoot'),
    `<button class="engine" data-pop="engine" data-focus="engine" type="button"><span class="dot ${cls}"></span><span>${esc(t(mode))}</span></button>` +
      `<button class="icon-btn" data-pop="settings" data-focus="settings" title="${esc(t('settingsTitle'))}" aria-label="${esc(t('settingsTitle'))}" type="button">${IC.gear}</button>`
  );
}

/* ---------- Approvals waiting in other chats ---------- */
function renderApprovalBar() {
  const seen = new Set();
  const others = ((S.state && S.state.pendingPrompts) || []).filter((p) => {
    if ((S.mode === 'chat' && p.id === S.currentId) || seen.has(p.id)) return false;
    return seen.add(p.id);
  });
  paint(
    $('#approvalBar'),
    others
      .map(
        (p) =>
          `<div class="approval-row"><span class="dot warn"></span><p><b>${esc(p.agentName || agentName(p.agent))}</b> ${esc(t('asksIn'))} <bdi>${esc(p.sessionTitle || '')}</bdi></p>` +
          `<button class="btn sm" data-open-id="${esc(p.id)}" type="button">${esc(t('reviewAsk'))}</button></div>`
      )
      .join('')
  );
}

function renderShell() {
  renderChrome();
  renderSidebar();
  renderLimits();
  renderFoot();
  renderApprovalBar();
}
