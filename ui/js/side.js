'use strict';

/* Side column: conversations, limits, engine. Plus the bar for approvals waiting in other chats. */

const SCOPES = ['all', 'live', 'rooms', 'archive'];

function renderChrome() {
  document.documentElement.lang = S.lang;
  document.documentElement.dir = S.lang === 'ar' ? 'rtl' : 'ltr';
  document.documentElement.dataset.theme = S.theme;
  $('#brandName').textContent = t('brand');
  const info = (S.state && S.state.appInfo) || {};
  const ver = info.version || (S.state && S.state.version) || '';
  const built = info.builtAt ? fmtDate(info.builtAt, { dateStyle: 'medium', timeStyle: 'short' }) : '';
  const verEl = $('#appVersion');
  if (verEl) {
    verEl.textContent = ver;
    verEl.title = ver ? (built ? `${t('appVersion')}: ${ver} · ${built}` : `${t('appVersion')}: ${ver}`) : '';
  }
  $('#searchIcon').innerHTML = IC.search;
  $('#searchInput').placeholder = t('search');
  $('#searchInput').setAttribute('aria-label', t('search'));
  $('#newChatBtn').innerHTML = `${IC.plus} ${esc(t('newChat'))}`;
  $('#newChatBtn').title = 'Ctrl+N';
  const rSide = $('#refreshSideBtn');
  if (rSide) {
    rSide.innerHTML = IC.refresh;
    rSide.title = t('refreshChats');
    rSide.setAttribute('aria-label', t('refreshChats'));
    rSide.classList.toggle('is-spinning', !!S.spin.side);
  }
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
const isLiveRow = (it) => it.source === 'orca' || it.source === 'room' || (!!it.directCodex && (it.state === 'working' || it.state === 'waiting_reset'));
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

const RECENT_MS = 2 * 24 * 60 * 60 * 1000;
const isBusyRow = (it) => it.state === 'working' || it.state === 'waiting';

/** Remembers the chats that finished while the person was looking at something else. */
function noteFinished(before, now) {
  const were = new Set((before || []).filter(isBusyRow).map((x) => x.id));
  for (const it of now) {
    if (isBusyRow(it)) S.fresh.delete(it.id);
    else if (were.has(it.id) && it.state !== 'waiting_reset' && !(S.mode === 'chat' && S.currentId === it.id && document.hasFocus())) S.fresh.add(it.id);
  }
  Memo.set('fresh', [...S.fresh].slice(-60));
}

function sawChat(id) {
  if (S.fresh.delete(id)) Memo.set('fresh', [...S.fresh]);
}

/** Where a conversation belongs in the list, and what it needs or is doing: [group, css class, text, isUnread]. */
function rowState(it, asking) {
  const [group, cls, text] = stateOf(it, asking);
  const unread = !group && S.fresh.has(it.id);
  return [group, cls, text, unread];
}

function stateOf(it, asking) {
  const rule = it.sessionId && S.state && S.state.autoContinue ? S.state.autoContinue[it.sessionId] : null;
  if (asking.has(it.id) || it.state === 'waiting') return ['needsYou', 'need', t('waitingYou')];
  if (it.state === 'working') {
    const who = (it.atWork || []).length ? joinNames(it.atWork) : '';
    return ['workingNow', '', [t(it.workflowStage ? 'stage_' + it.workflowStage : 'working'), who].filter(Boolean).join(': ')];
  }
  if (it.awaitingGo) return [Date.now() - (it.updatedAt || 0) < RECENT_MS ? 'needsYou' : '', 'need', t(it.openPlan ? 'planWaits' : 'goWaits')];
  if (it.state === 'waiting_reset') return ['', 'need', t('resumesAt', fmtClock(it.resumeAt))];
  if (rule && rule.enabled && rule.status === 'waiting_reset') return ['', 'need', t('resumesAt', fmtClock(rule.resumeAt))];
  if (it.state === 'limit') return ['', 'fail', t('limitReached')];
  if (it.state === 'error') return ['', 'fail', t('stoppedEarly')];
  return ['', '', ''];
}

function isSessionPinned(it) {
  if (!it) return false;
  if (typeof it.pinned === 'boolean') return it.pinned;
  const list = (S.prefs && S.prefs.pinnedSessions) || [];
  return list.includes(it.id);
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
  const groups = new Map(['needsYou', 'pinned', 'workingNow', 'today', 'yesterday', 'thisWeek', 'older'].map((g) => [g, []]));
  const shown = rows.slice(0, S.listLimit || 150);
  for (const it of shown) {
    const [rawGroup, cls, text, unread] = rowState(it, asking);
    const pinned = isSessionPinned(it);
    const targetGroup = rawGroup === 'needsYou' ? 'needsYou' : pinned ? 'pinned' : rawGroup || dayGroup(it.updatedAt || 0);
    const who = rowAgents(it).slice(0, 3);
    const marks = it.isRoom ? who.map((id) => mark(id, 's')).join('') : mark(it.agent);
    const folder = it.workspace && it.workspace !== '~' ? it.workspace : '';
    const place = `<bdi dir="ltr">${esc(folder || (text ? '' : it.agentName || agentName(it.agent)))}</bdi>`;
    const sub = text ? `<span class="${cls}">${esc(text)}</span>${folder ? `<span class="at">· ${place}</span>` : ''}` : place;
    const doing = rawGroup === 'workingNow' ? toolLine(it.activity) : '';
    const fullTime = it.updatedAt ? t('lastActivityAt', fmtDate(it.updatedAt, { dateStyle: 'medium', timeStyle: 'short' })) : '';
    const rightCell =
      rawGroup === 'workingNow'
        ? `<span class="spin s live" title="${esc(t('workingNow'))}"></span>`
        : rawGroup === 'needsYou'
          ? `<span class="dot warn"></span>`
          : `<span class="row-meta" title="${esc(fullTime)}">${unread ? `<span class="dot ok" title="${esc(t('justDone'))}"></span>` : ''}${esc(relTime(it.updatedAt))}</span>`;
    const pinLabel = t(pinned ? 'unpinChat' : 'pinChat');
    groups.get(targetGroup).push(
      `<div class="chat-item${pinned ? ' is-pinned' : ''}">` +
        `<button class="chat-row${rawGroup === 'workingNow' ? ' working' : ''}" data-open-id="${esc(it.id)}" aria-current="${S.mode === 'chat' && it.id === S.currentId}" title="${esc(it.title || '')}" type="button">` +
        `<span class="marks">${marks}</span><span><b class="any">${esc(it.title || t('newChat'))}</b><small class="about">${sub}</small>${doing ? `<small>${doing}</small>` : ''}</span>` +
        `<small>${rightCell}</small></button>` +
        `<button class="pin-btn" data-pin-id="${esc(it.id)}" title="${esc(pinLabel)}" aria-label="${esc(pinLabel)}" aria-pressed="${pinned}" type="button">${IC.pin}</button>` +
        `</div>`
    );
  }
  let html = '';
  for (const [name, items] of groups) if (items.length) html += `<div class="side-group">${esc(t(name))}</div>${items.join('')}`;
  if (rows.length > shown.length) html += `<button class="btn quiet sm" data-act="more-rows" type="button">${esc(t('showMore', rows.length - shown.length))}</button>`;
  paint(list, html);
}

/* ---------- Limits ---------- */
const STATUS_KEYS = { ok: 'live', stale: 'stale', after_run: 'afterRun', network: 'netDown', fetching: 'fetching', signin: 'signin', no_subscription: 'noSub', cli_missing: 'cliMissing', orca_down: 'orcaDown' };
const limitStatus = (code) => t(STATUS_KEYS[code] || 'unavailable');

function renderLimits() {
  const all = (S.state && S.state.limits && S.state.limits.providers) || [];
  const shown = inOrder(all.filter((p) => p.visible), (p) => p.id);
  const pairs = new Map(shown.map((p) => [p.id, limitPair(p)]));
  const cell = (pair, key) => {
    const x = pair.find((y) => y.key === key);
    if (!x) return '<span class="lim-use"></span>';
    return (
      `<span class="lim-use"${resetTitle(x)}><em class="${levelOf(x.used)}">${x.used == null ? '—' : `${x.used}%`}</em>${meter(x.used || 0)}` +
      `<small>${esc(fmtResetShort(x.resetsAt) || '—')}</small></span>`
    );
  };
  const busy = !!S.spin.limits || $('#limits')._busy;
  paint(
    $('#limits'),
    `<header><span>${esc(t('limitsUsed'))}</span><button class="icon-btn${busy ? ' is-spinning' : ''}" data-act="refresh-limits" data-focus="refresh-limits" title="${esc(t('refreshLimits'))}" aria-label="${esc(t('refreshLimits'))}"${busy ? ' disabled' : ''} type="button">${IC.refresh}</button></header>` +
      (shown.some((p) => pairs.get(p.id).length)
        ? `<div class="limit-heads" aria-hidden="true"><span></span><span>${esc(t('short5h'))}</span><span>${esc(t('shortWeek'))}</span></div>`
        : '') +
      '<div class="limit-rows" data-sort>' +
      shown
        .map((p) => {
          const pair = pairs.get(p.id);
          return (
            `<button class="limit-row${p.stale ? ' stale' : ''}" data-pop="limit" data-arg="${esc(p.id)}" data-sort-id="${esc(p.id)}" data-focus="lim-${esc(p.id)}" type="button">` +
            `<span class="lim-name" title="${esc(p.stale ? limitStatus(p.status) : t('dragHint'))}"><b dir="ltr">${esc(p.name)}</b>${pair.length ? `<small>${esc(p.stale ? t('staleShort') : t('resetsLabel'))}</small>` : ''}</span>` +
            `${pair.length ? cell(pair, 'short5h') + cell(pair, 'shortWeek') : `<span class="hint">${esc(limitStatus(p.status))}</span>`}</button>`
          );
        })
        .join('') +
      '</div>'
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
  const mobileOn = S.mobile ? S.mobile.running : !!(S.prefs && S.prefs.mobileRemoteEnabled);
  paint(
    $('#sideFoot'),
    `<button class="engine" data-pop="engine" data-focus="engine" type="button"><span class="dot ${cls}"></span><span>${esc(t(mode))}</span></button>` +
      `<button class="icon-btn mobile-btn${mobileOn ? ' on' : ''}" data-pop="mobile" data-focus="mobile" title="${esc(t('mobileTitle'))}" aria-label="${esc(t('mobileTitle'))}" type="button">${IC.phone}</button>` +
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
