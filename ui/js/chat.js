'use strict';

/* An open conversation: one agent, or a room of several. */

const seenDetails = new Map(); // last known state of recent chats, so switching back is instant
const openActivities = new Set(); // expanded tool-activity rows preserved across live polling

/* ---------- Messages sent but not yet in the transcript ---------- */
const sameText = (a, b) => String(a || '').trim() === String(b || '').trim();
const countOf = (items, text) => (items || []).filter((x) => x.role === 'user' && sameText(x.text, text)).length;

function addPending(id, text, seen) {
  const entry = { text, seen, at: Date.now() };
  (S.pending[id] = S.pending[id] || []).push(entry);
  return entry;
}

function dropPending(id, entry) {
  S.pending[id] = (S.pending[id] || []).filter((p) => p !== entry);
}

function settlePending(id, detail) {
  S.pending[id] = (S.pending[id] || []).filter(
    (p) =>
      p.sending ||
      (countOf(detail.items, p.text) <= p.seen &&
        !(detail.queuedMessages || []).some((q) => sameText(q.text, p.text)) &&
        Date.now() - p.at < 45e3)
  );
}

const pendingHere = () => S.pending[S.currentId] || [];
const isWorking = () => !!S.detail && S.detail.live && (S.detail.working || pendingHere().length > 0);
const isTeam = () => !!S.detail && S.detail.isRoom && S.detail.roomMode === 'team';
/** A room that discusses, does the work and reviews it, with a lead or without one. */
const isTogether = () => !!S.detail && S.detail.isRoom && S.detail.roomMode !== 'parallel';
const autoRule = () => {
  const d = S.detail;
  const rule = d && !d.isRoom && (d.autoContinue || (S.state && S.state.autoContinue && S.state.autoContinue[d.sessionId]));
  return rule && rule.enabled ? rule : null;
};

/* ---------- Opening and refreshing ---------- */
function openChat(id) {
  if (!id || (S.mode === 'chat' && S.currentId === id && S.detail)) return;
  closePopover();
  S.mode = 'chat';
  S.currentId = id;
  invoke('set_active_chat', { id }).catch(() => {});
  S.detail = seenDetails.get(id) || null;
  S.detailMisses = 0;
  S.sel = { agent: '', model: '', effort: '', touched: false };
  S.chatSearch = { open: false, query: '', matches: [], index: 0 };
  S.filesDrawer = { open: false, loading: false, data: null };
  sawChat(id);
  $('#canvas').innerHTML =
    '<header class="chat-head" id="chatHead"></header><div class="members" id="members" data-sort></div>' +
    '<div class="find-bar" id="findBar" hidden></div>' +
    '<div class="chat-body"><div class="stream"><div class="messages" id="messages"><div id="msgs"></div></div>' +
    `<button class="btn sm sel-quote-pop" id="selQuotePop" data-act="quote-selection" type="button" hidden>${IC.quote} ${esc(t('quote'))}</button>` +
    `<button class="btn sm jump" id="jump" data-act="jump" type="button" hidden>${IC.down} ${esc(t('jumpDown'))}</button></div>` +
    '<aside class="files-drawer" id="filesDrawer" hidden></aside></div>' +
    '<div class="dock" id="dock" hidden><div><div class="status" id="status" role="status"></div><div id="composerSlot"></div></div></div>';
  $('#messages').addEventListener('scroll', () => {
    syncJump();
    hideSelectionQuote();
  }, { passive: true });
  $('#messages').addEventListener('mouseup', () => setTimeout(updateSelectionQuotePill, 10));
  $('#messages').addEventListener('keyup', () => setTimeout(updateSelectionQuotePill, 10));
  if (S.detail) renderChat(true);
  else paint($('#msgs'), pendingHere().length ? '' : '<div class="blank"><span class="spin"></span></div>');
  renderSidebar();
  renderApprovalBar();
  refreshDetail(true);
  invoke('save_prefs', { next: (S.prefs = Object.assign({ theme: S.theme, lang: S.lang }, S.prefs, { lastSessionId: id })) }).catch(() => {});
}

const loading = new Map();

/** Reads the open chat again. Calls made while one is running share it. */
function refreshDetail(first) {
  const id = S.currentId;
  if (S.mode !== 'chat' || !id) return Promise.resolve();
  if (loading.has(id)) return loading.get(id);
  const job = invoke('get_session_detail', { id })
    .then((detail) => {
      settlePending(id, detail);
      seenDetails.delete(id);
      seenDetails.set(id, detail);
      if (seenDetails.size > 12) seenDetails.delete(seenDetails.keys().next().value);
      if (S.currentId !== id || S.mode !== 'chat') return;
      S.detailMisses = 0;
      S.detail = detail;
      renderChat(first);
    })
    .catch((err) => {
      if (S.currentId !== id || S.mode !== 'chat') return;
      S.detailMisses += 1;
      if (S.detail) renderStatus();
      else {
        paint(
          $('#msgs'),
          `<div class="blank"><p>${esc(friendlyError(err))}</p><button class="btn" data-act="retry-chat" type="button">${IC.refresh} ${esc(t('tryAgain'))}</button></div>`
        );
      }
    })
    .finally(() => loading.delete(id));
  loading.set(id, job);
  return job;
}

/** Reads the chat after a change, skipping an answer that was already on its way before it. */
async function reloadDetail() {
  if (loading.has(S.currentId)) await loading.get(S.currentId);
  return refreshDetail();
}

/* ---------- Top of the chat ---------- */
function renderHead() {
  const d = S.detail;
  if ($('#chatHead input')) return; // being renamed
  const sub = [];
  if (!d.isRoom) sub.push(`<span>${esc(d.agentName || agentName(d.agent))}</span>`);
  if (d.directCodex) sub.push(`<span>${esc(t('directCodexTag'))}</span>`);
  if (d.workspace && d.workspace !== '~') sub.push(`<span dir="ltr" title="${esc(d.workspacePath || d.workspace)}">${esc(d.workspace)}</span>`);
  if (d.contextUsage) sub.push(`<span>${esc(t('memoryFull', Math.round(d.contextUsage.percentage)))}</span>`);
  const rule = autoRule();
  const btn = (pop, icon, label, cls) =>
    `<button class="btn sm ${cls || 'quiet'}" data-pop="${pop}" data-focus="${pop}" title="${esc(label)}" type="button">${icon} <span>${esc(label)}</span></button>`;
  let actions = '';
  const pinnedRow = (S.sessions || []).find((x) => x.id === d.id);
  const pinned = pinnedRow ? isSessionPinned(pinnedRow) : ((S.prefs && S.prefs.pinnedSessions) || []).includes(d.id);
  const pinLabel = t(pinned ? 'unpinChat' : 'pinChat');
  actions += `<button class="icon-btn${pinned ? ' active' : ''}" data-pin-id="${esc(d.id)}" data-focus="pin-chat" title="${esc(pinLabel)}" aria-label="${esc(pinLabel)}" aria-pressed="${pinned}" type="button">${IC.pin}</button>`;
  actions += `<button class="icon-btn${S.chatSearch.open ? ' active' : ''}" data-act="toggle-search" data-focus="toggle-search" title="${esc(t('findInChat'))}" aria-label="${esc(t('findInChat'))}" type="button">${IC.search}</button>`;
  if (d.workspacePath) {
    actions += `<button class="icon-btn${S.filesDrawer.open ? ' active' : ''}" data-act="toggle-files" data-focus="toggle-files" title="${esc(t('filesTitle'))}" aria-label="${esc(t('filesTitle'))}" type="button">${IC.files}</button>`;
  }
  actions += `<button class="icon-btn${S.spin.chat ? ' is-spinning' : ''}" data-act="refresh-chat" data-focus="refresh-chat" title="${esc(t('refreshChat'))}" aria-label="${esc(t('refreshChat'))}" type="button">${IC.refresh}</button>`;
  if (d.live && !d.isRoom) actions += btn('auto', rule ? '<i class="dot ok"></i>' : IC.repeat, t('autoTitle'));
  if (d.live && d.isRoom) actions += btn('room', IC.gear, t('roomSettings'));
  if (d.live && !d.directCodex) actions += btn('add-agent', IC.plus, t('addAgent'));
  if (d.live) actions += `<button class="icon-btn" data-pop="chat-menu" data-focus="chat-menu" title="${esc(t('more'))}" aria-label="${esc(t('more'))}" type="button">${IC.more}</button>`;
  paint(
    $('#chatHead'),
    `${d.isRoom ? '' : mark(d.agent)}<div class="grow"><h1 class="chat-title any" id="chatTitle">${esc(d.title || t('newChat'))}</h1><div class="chat-sub">${sub.join('')}</div></div>${actions}`
  );
}

function memberNote(p) {
  if (p.turnState === 'limit') return `<small class="fail">${esc(p.limitResetsAt ? t('resumesAt', fmtClock(p.limitResetsAt)) : t('limitReached'))}</small>`;
  if (!p.active) return `<small>${esc(t('muted'))}</small>`;
  if (p.turnState === 'failed') return `<small class="fail">${esc(t('failed'))}</small>`;
  const m = findModel(p.agent, p.model);
  return p.model ? `<small dir="ltr">${esc((m && m.id === p.model && m.label) || p.model)}</small>` : '';
}

function renderMembers() {
  const d = S.detail;
  for (const p of d.participants || []) {
    const before = S.models[p.agent];
    if (p.model && !before) ensureModels(p.agent).then((now) => now !== before && S.detail && S.detail.id === d.id && renderMembers());
  }
  paint(
    $('#members'),
    !d.isRoom
      ? ''
      : inOrder(d.participants, (p) => p.agent)
          .map(
            (p) =>
              `<button class="member${p.active ? '' : ' off'}" data-pop="member" data-arg="${esc(p.agent)}" data-sort-id="${esc(p.agent)}" title="${esc(t('dragHint'))}" data-focus="member-${esc(p.agent)}" type="button">` +
              `${mark(p.agent, 's')}<span>${esc(p.name)}</span>${isTeam() && p.role === 'lead' ? `<small class="lead">${esc(t('roleLead'))}</small>` : ''}` +
              `${p.working ? '<span class="spin s live"></span>' : ''}${p.readsLater ? `<small>${esc(t('readsLater'))}</small>` : p.editing ? `<small class="edits">${esc(t('editing'))}</small>` : memberNote(p)}</button>`
          )
          .join('')
  );
}

/* ---------- Transcript ---------- */
const STAGE_TONE = {
  plan_agreed: 'good', approved: 'good', approved_partial: 'warn', completed: 'good', unreviewed: 'warn', unresolved: 'warn',
  interrupted: 'warn', files_touched: 'warn', vote_result: 'good', waiting_reset: 'warn', limit_hit: 'warn', limit_paused: 'bad', agent_failed: 'bad', stop_failed: 'bad', nobody_active: 'warn',
};

function stageText(it) {
  const who = it.agentName || '';
  const extra = it.text || '';
  if (it.stage === 'limit_hit') return t('stage_limit_hit', who, fmtReset(extra));
  if (it.stage === 'agent_failed') return t('stage_agent_failed', who, friendlyError(extra));
  if (it.stage === 'option_ignored') return t('stage_option_ignored', who, warningText(extra));
  if (['vote_result', 'files_touched', 'plan_agreed'].includes(it.stage)) return t('stage_' + it.stage, who, extra);
  const label = t('stage_' + it.stage);
  if (label === 'stage_' + it.stage) return extra || who;
  const tail = extra || who;
  return tail ? `${label} · ${tail}` : label;
}

const warningText = (code) => (t('warn_' + code) === 'warn_' + code ? code : t('warn_' + code));

function showWarnings(res) {
  for (const w of res.warnings || []) toast(warningText(String(w)), true);
}

function renderItemImages(images) {
  if (!Array.isArray(images) || !images.length) return '';
  return `<div class="chat-imgs">${images
    .map((im) => {
      const src = String((im && im.src) || '').trim();
      if (!src) return '';
      const alt = String((im && im.alt) || '');
      if (/^(https?:\/\/|data:image\/)/i.test(src)) {
        return `<span class="chat-img-wrap"><img class="chat-img" src="${esc(src)}" alt="${esc(alt)}" loading="lazy"></span>`;
      }
      return `<span class="chat-img-wrap" data-local-img="${esc(src)}"><img class="chat-img" alt="${esc(alt)}" loading="lazy"></span>`;
    })
    .join('')}</div>`;
}

function activitySummaryText(act) {
  const c = act.counts || {};
  const parts = [];
  if (c.commands > 0) parts.push(t('actCmd', c.commands));
  if (c.reads > 0) {
    const files = Array.isArray(act.files) ? act.files : [];
    if (c.reads === 1 && files.length === 1) parts.push(t('actReadOne', files[0]));
    else parts.push(t('actRead', c.reads));
  }
  if (c.edits > 0) parts.push(t('actEdit', c.edits));
  if (c.searches > 0) parts.push(t('actSearch', c.searches));
  if (c.stoppedTasks > 0) parts.push(t('actStopped', c.stoppedTasks));
  if (c.agents > 0) parts.push(t('actAgent', c.agents));
  if (c.other > 0) parts.push(t('actOther', c.other));
  if (c.failed > 0) parts.push(t('actFailed', c.failed));
  if (!parts.length) return act.running ? t('actWorking') : '';
  return parts.join(S.lang === 'ar' ? '، ' : ', ');
}

function renderThumbTag(im) {
  const src = String((im && im.src) || '').trim();
  if (!src) return '';
  const alt = String((im && im.alt) || '');
  if (/^(https?:\/\/|data:image\/)/i.test(src)) {
    return `<span class="chat-img-wrap act-thumb-wrap"><img class="chat-img act-thumb" src="${esc(src)}" alt="${esc(alt)}" title="${esc(alt)}" loading="lazy"></span>`;
  }
  return `<span class="chat-img-wrap act-thumb-wrap" data-local-img="${esc(src)}"><img class="chat-img act-thumb" alt="${esc(alt)}" title="${esc(alt)}" loading="lazy"></span>`;
}

function activityHtml(act) {
  const summary = activitySummaryText(act);
  const imgs = Array.isArray(act.images) ? act.images : [];
  const steps = Array.isArray(act.steps) ? act.steps : [];
  const id = String(act.id || act.itemId || '');
  const isOpen = id && openActivities.has(id);
  const extra = imgs.length > 3 ? `<span class="act-more">+${imgs.length - 3}</span>` : '';
  const preview = imgs.length
    ? `<span class="act-thumbs">${extra}${imgs.slice(-3).map(renderThumbTag).join('')}</span>`
    : '';
  const stepRows = steps
    .map((st) => {
      const cls = st.failed ? ' fail' : st.running ? ' live' : '';
      const dot = st.running ? '<span class="spin s live"></span>' : `<i class="act-dot${cls}"></i>`;
      return `<li class="act-step${cls}">${dot}<span class="act-step-lbl any">${esc(st.label || st.name || '')}</span></li>`;
    })
    .join('');
  const allImgs = imgs.length > 3
    ? `<div class="act-all-thumbs">${imgs.map(renderThumbTag).join('')}</div>`
    : '';
  const clock = act.at ? `<time class="sub-time">${esc(fmtClock(act.at))}</time>` : '';
  return (
    `<details class="act-group${act.running ? ' is-live' : ''}" data-act-id="${esc(id)}"${isOpen ? ' open' : ''}>` +
    `<summary class="act-summary">` +
    `<span class="act-label">${act.running ? '<span class="spin s live"></span>' : ''}<span class="any">${esc(summary)}</span><span class="act-chev">${IC.chev}</span></span>` +
    `<span class="act-right">${preview}${clock}</span></summary>` +
    `<div class="act-body">${stepRows ? `<ul class="act-steps">${stepRows}</ul>` : ''}${allImgs}</div></details>`
  );
}

/** One member's words: one message, or several it wrote in a row, under a single header. */
function saidHtml(group, speaker) {
  const last = group[group.length - 1];
  const meta = [...group].reverse().find((x) => x.type === 'message') || last;
  const id = meta.agent || last.agent || speaker;
  const authorLabel = meta.agentName || agentName(id);
  const known = meta.model && modelList(id).find((m) => m.id === meta.model);
  const info = [known ? known.label || known.id : meta.model, meta.effort, fmtClock(last.at || meta.at)].filter(Boolean).join(' · ');
  const tag = (cls, key) => `<span class="verdict ${cls}">${esc(t(key))}</span>`;
  const checked = group.map((x) => x.planVerdict).filter(Boolean).pop();
  const verdict = meta.verdict
    ? tag(meta.verdict, 'verdict_' + meta.verdict)
    : checked
      ? tag(checked === 'ok' ? '' : 'changes', checked === 'ok' ? 'planOk' : 'planChange')
      : meta.plan
        ? tag('plan', 'thePlan')
        : '';
  const hasCopyableText = group.some((x) => x.type === 'message' || x.type === 'progress');
  const text = group
    .map((x) => {
      if (x.type === 'activity') return activityHtml(x);
      if (x.type === 'progress') {
        const pt = x.at ? `<time class="sub-time">${esc(fmtClock(x.at))}</time>` : '';
        return `<div class="md progress-note"${x.sessionId ? ` data-session-id="${esc(x.sessionId)}"` : ''}>${window.MD.render(x.text, t('copy'))}${pt}</div>`;
      }
      return `<div class="md msg-body"${x.sessionId ? ` data-session-id="${esc(x.sessionId)}"` : ''}>${window.MD.render(x.text, t('copy'))}${renderItemImages(x.images)}</div>`;
    })
    .join('');
  const msgIdx = Number.isInteger(last._idx) ? last._idx : meta._idx;
  const quoteBtn = hasCopyableText && S.detail && S.detail.live
    ? `<button class="icon-btn" data-quote-msg data-author="${esc(authorLabel)}" title="${esc(t('quote'))}" aria-label="${esc(t('quote'))}" type="button">${IC.quote}</button>`
    : '';
  const branchBtn = Number.isInteger(msgIdx)
    ? `<button class="icon-btn" data-branch-msg="${msgIdx}" title="${esc(t('branchFromHere'))}" aria-label="${esc(t('branchFromHere'))}" type="button">${IC.branch}</button>`
    : '';
  const copyBtn = hasCopyableText
    ? `<button class="icon-btn" data-copy-msg title="${esc(t('copy'))}" aria-label="${esc(t('copy'))}" type="button">${IC.copy}</button>`
    : '';
  const actionWrap = (quoteBtn || branchBtn || copyBtn)
    ? `<span class="msg-acts">${quoteBtn}${branchBtn}${copyBtn}</span>`
    : '';
  return (
    `<div class="said who${meta.plan ? ' plan' : ''}" data-agent="${agentKey(id)}"${Number.isInteger(msgIdx) ? ` data-msg-idx="${msgIdx}"` : ''}><header>${mark(id, 's')}<b>${esc(authorLabel)}</b>${verdict}<small><bdi>${esc(info)}</bdi></small>` +
    `${actionWrap}</header>` +
    `${meta.vote ? `<details class="vote"><summary>${esc(t('voteNotes'))}</summary>${text}</details>` : text}</div>`
  );
}

/** Improvements the reviewers noted, with what the lead thinks of each, for the person to pick from. */
function ideasHtml(it) {
  const left = it.ideas.some((x) => !x.taken);
  const rows = it.ideas.map((x, i) => {
    const lead = x.leadAgrees == null ? '' : `<b class="${x.leadAgrees ? 'for' : 'against'}">${esc(t(x.leadAgrees ? 'leadFor' : 'leadAgainst', it.agentName || ''))}</b>${x.leadSays ? `: <bdi>${window.MD.inline(x.leadSays)}</bdi>` : ''}`;
    return (
      `<label class="choice idea${x.taken ? ' taken' : ''}"><input type="checkbox" value="${i}"${x.taken ? ' checked disabled' : ''}><span class="any">${window.MD.inline(x.text)}</span>` +
      `<small>${esc(x.taken ? t('ideaTaken') : t('ideaFrom', joinNames(x.by.map(agentName))))}</small>${lead ? `<small>${lead}</small>` : ''}</label>`
    );
  });
  return (
    `<section class="ideas" data-offer="${esc(it.id)}"><header><h3>${esc(t('ideasTitle'))}</h3>${left ? `<p>${esc(t('ideasHint'))}</p>` : ''}</header><div>${rows.join('')}</div>` +
    `${left ? `<div class="row"><button class="btn sm primary" data-act="do-ideas" type="button">${esc(t('doIdeas'))}</button></div>` : ''}</section>`
  );
}

async function doIdeas(button) {
  const offer = button.closest('.ideas');
  const picks = $$('input:checked:not(:disabled)', offer).map((x) => Number(x.value));
  if (!picks.length) return toast(t('pickIdea'), true);
  if (isWorking()) return toast(t('errRoomBusy'), true);
  if (await attempt(() => invoke('room_do_ideas', { roomId: S.currentId, messageId: offer.dataset.offer, picks }), button)) {
    await reloadDetail();
    renderChat(true);
    refreshSessions(false);
  }
}

/** Puts the messages each member wrote between two events together, in the order members first spoke. */
function groupItems(items) {
  const out = [];
  let open = new Map();
  items.forEach((raw, idx) => {
    const it = Object.assign({ _idx: idx }, raw);
    if (it.type === 'progress' || it.type === 'activity') {
      const key = `${it.agent || ''}`;
      if (!open.has(key)) {
        open.set(key, []);
        out.push({ type: 'said', group: open.get(key) });
      }
      open.get(key).push(it);
      return;
    }
    if (it.type !== 'message' || it.role === 'user') {
      open = new Map();
      out.push(it);
      return;
    }
    if (!String(it.text || '').trim() && !(Array.isArray(it.images) && it.images.length)) return;
    const key = `${it.agent || ''}${it.vote ? ':vote' : it.plan ? ':plan' : ''}`;
    if (!open.has(key)) {
      open.set(key, []);
      out.push({ type: 'said', group: open.get(key) });
    }
    open.get(key).push(it);
  });
  return out;
}

function itemHtml(it, speaker) {
  if (it.type === 'message') {
    const hasTxt = !!String(it.text || '').trim();
    const tm = it.at ? `<time class="msg-time">${esc(fmtClock(it.at))}</time>` : '';
    const copyBtn = hasTxt
      ? `<button class="icon-btn me-act" data-copy-msg title="${esc(t('copy'))}" aria-label="${esc(t('copy'))}" type="button">${IC.copy}</button>`
      : '';
    const quoteBtn = hasTxt && S.detail && S.detail.live
      ? `<button class="icon-btn me-act" data-quote-msg title="${esc(t('quote'))}" aria-label="${esc(t('quote'))}" type="button">${IC.quote}</button>`
      : '';
    const branchBtn = Number.isInteger(it._idx)
      ? `<button class="icon-btn me-act" data-branch-msg="${it._idx}" title="${esc(t('branchFromHere'))}" aria-label="${esc(t('branchFromHere'))}" type="button">${IC.branch}</button>`
      : '';
    const metaRow = (tm || copyBtn || quoteBtn || branchBtn)
      ? `<div class="me-meta">${tm}${copyBtn}${quoteBtn}${branchBtn}</div>`
      : '';
    return `<div class="said me"${Number.isInteger(it._idx) ? ` data-msg-idx="${it._idx}"` : ''}><div class="md">${window.MD.render(it.text, t('copy'))}${renderItemImages(it.images)}</div>${metaRow}</div>`;
  }
  if (it.type === 'said') return saidHtml(it.group, speaker);
  if (it.type === 'compaction') {
    return `<div class="event"><span>${esc(it.idle ? t('compactedIdle', fmtClock(it.at)) : t('compactedManual'))}</span></div>`;
  }
  if (it.type === 'switch') return `<div class="event"><span>${esc(t('switched', agentName(it.from), agentName(it.to)))}</span></div>`;
  // The Lead's opinions show in the offer itself
  if (it.type === 'stage' && it.stage === 'ideas') return it.ideas && it.ideas.length ? ideasHtml(it) : '';
  if (it.type === 'stage') return `<div class="event ${STAGE_TONE[it.stage] || ''}"><span>${esc(stageText(it))}</span></div>`;
  if (it.type === 'divider') return `<div class="event"><span>${esc(it.hiddenCount ? t('hiddenMsgs', it.hiddenCount) : it.text || '…')}</span></div>`;
  if (it.type === 'note') {
    if (it.tone === 'stopped') return `<div class="event"><span>${esc(t('stoppedHere'))}</span></div>`;
    return it.tone === 'error' ? `<div class="fault any">${esc(friendlyError(it.text))}</div>` : `<div class="event"><span>${esc(it.text)}</span></div>`;
  }
  return '';
}

/** A request for permission, or one or more questions, waiting for the person. */
function askHtml(pr) {
  const sid = pr.sessionId || S.detail.sessionId;
  const who = pr.agent || S.detail.agent;
  const key = `data-sid="${esc(sid)}" data-item="${esc(pr.itemId)}" data-rev="${esc(pr.revision)}"`;
  const head = `<header>${mark(who, 's')} ${esc(t(pr.kind === 'question' ? 'asksYou' : 'asksPermission', agentName(who)))}</header>`;
  if (pr.kind !== 'question') {
    const raw = pr.detail && typeof pr.detail.command === 'string' ? pr.detail.command : pr.detail;
    const detail = typeof raw === 'string' ? raw : raw ? JSON.stringify(raw, null, 2) : '';
    return (
      `<section class="ask">${head}<h3 class="any">${esc(pr.title || t('waitingYou'))}</h3>` +
      (pr.description ? `<div class="md">${window.MD.render(pr.description, t('copy'))}</div>` : '') +
      (detail && !sameText(detail, pr.description) ? `<pre>${esc(detail.slice(0, 6000))}</pre>` : '') +
      `<div class="row">${(pr.options || [])
        .map((o, i) => `<button class="btn sm ${i ? '' : 'primary'}" data-approve="${esc(o.id)}" ${key} type="button">${esc(o.label)}</button>`)
        .join('')}<button class="btn sm quiet" data-act="reveal" type="button">${IC.ext} ${esc(t('openInOrca'))}</button></div></section>`
    );
  }
  const fields = (pr.questions || []).map((q, i) => {
    const type = q.multiSelect ? 'checkbox' : 'radio';
    const options = q.options || [];
    return (
      `<fieldset data-q="${esc(q.id || '')}"${q.skippable ? ' data-skip' : ''}><legend class="any">${esc(q.question || pr.title || '')}</legend>` +
      options
        .map(
          (o) =>
            `<label class="choice"><input type="${type}" name="q${i}-${esc(pr.itemId)}" value="${esc(o.id)}"><span class="any">${esc(o.label)}</span>${o.description ? `<small class="any">${esc(o.description)}</small>` : ''}</label>`
        )
        .join('') +
      (q.freeTextQuestionId || q.freeTextInput || !options.length
        ? `<input class="input any" data-other placeholder="${esc((q.freeTextInput && q.freeTextInput.placeholder) || t(options.length ? 'otherAnswer' : 'yourAnswer'))}">`
        : '') +
      '</fieldset>'
    );
  });
  return `<section class="ask"><form data-answer ${key}>${head}${fields.join('')}<div class="row"><button class="btn sm primary" type="submit">${esc(t('sendAnswer'))}</button></div></form></section>`;
}

async function sendAnswer(form) {
  const answers = [];
  for (const fs of $$('fieldset', form)) {
    const optionIds = $$('input:checked', fs).map((x) => x.value);
    const other = (($('[data-other]', fs) || {}).value || '').trim();
    if (!optionIds.length && !other) {
      if ('skip' in fs.dataset && $$('fieldset', form).length > 1) continue;
      return toast(t('answerAll'), true);
    }
    answers.push(Object.assign({ questionId: fs.dataset.q, optionIds }, other ? { other } : {}));
  }
  const only = answers.length === 1 && answers[0].optionIds.length === 1 && !answers[0].other && !$('input[type=checkbox]', form);
  if (!answers.length) return toast(t('answerAll'), true);
  const ok = await attempt(
    () =>
      invoke('respond_question', {
        sessionId: form.dataset.sid,
        itemId: form.dataset.item,
        revision: Number(form.dataset.rev),
        optionId: only ? answers[0].optionIds[0] : null,
        answers: only ? null : answers,
      }),
    $('button[type=submit]', form)
  );
  if (ok) afterAnswer();
}

function afterAnswer() {
  toast(t('answerSent'));
  reloadDetail();
  refreshState(true);
}

/** Updates only the entries that changed, so selected text and half-written answers survive. */
function paintList(box, blocks) {
  blocks.forEach((html, i) => {
    const old = box.children[i];
    if (old && old._html === html) return;
    const holder = document.createElement('div');
    holder.innerHTML = html;
    const node = holder.firstElementChild;
    node._html = html;
    if (old) old.replaceWith(node);
    else box.appendChild(node);
  });
  while (box.children.length > blocks.length) box.lastElementChild.remove();
  box._html = null;
}

function itemTimestamp(it) {
  if (!it) return 0;
  if (it.type === 'said') {
    const found = (it.group || []).find((x) => x.at > 0);
    return found ? Number(found.at) : 0;
  }
  return it.at > 0 ? Number(it.at) : 0;
}

function renderMessages(toEnd) {
  const d = S.detail;
  const box = $('#messages');
  const nearEnd = box.scrollHeight - box.scrollTop - box.clientHeight < 140;
  const blocks = [];
  if (d.hasOlder) blocks.push(`<div class="event"><span>${esc(t('olderInOrca'))}</span></div>`);
  let speaker = (d.agentsUsed && d.agentsUsed[0]) || d.agent;
  let lastDay = '';
  for (const it of groupItems(d.items || [])) {
    if (it.type === 'switch' && it.to) speaker = it.to;
    const ts = itemTimestamp(it);
    if (ts) {
      const dk = dayKey(ts);
      if (dk && dk !== lastDay) {
        lastDay = dk;
        blocks.push(`<div class="event day-sep"><span>${esc(dayDividerLabel(ts))}</span></div>`);
      }
    }
    const html = itemHtml(it, speaker);
    if (html) blocks.push(html);
  }
  for (const p of pendingHere()) blocks.push(`<div class="said me wait"><div class="md">${window.MD.render(p.text, t('copy'))}</div><div class="me-meta"><time class="msg-time">${esc(fmtClock(p.at))}</time></div></div>`);
  for (const pr of d.pendingPrompts || []) blocks.push(askHtml(pr));
  if (!blocks.length) blocks.push(`<div class="blank"><p>${esc(t('emptyChat'))}</p></div>`);
  paintList($('#msgs'), blocks);
  hydrateVisuals($('#msgs'));
  if (S.chatSearch.open && S.chatSearch.query.trim()) runChatSearch(false);
  if (toEnd || nearEnd) box.scrollTop = box.scrollHeight;
  syncJump();
}

/* ---------- Interactive visuals & local chat images ---------- */
let visualSeq = 0;
const localImageCache = new Map();

function buildVisualUrl({ kind, sessionId, file, src, theme, vid }) {
  const q = new URLSearchParams();
  q.set('kind', kind || 'orca');
  if (sessionId) q.set('sessionId', sessionId);
  if (file) q.set('file', file);
  if (src) q.set('src', src);
  q.set('theme', theme === 'light' ? 'light' : 'dark');
  q.set('id', vid);
  return `http://orcavisual.localhost/render?${q.toString()}`;
}

function buildMediaUrl({ src, sessionId, workspacePath }) {
  if (/^(https?:\/\/|data:)/i.test(src)) return src;
  const q = new URLSearchParams();
  q.set('src', src);
  if (sessionId) q.set('sessionId', sessionId);
  if (workspacePath) q.set('workspacePath', workspacePath);
  return `http://orcavisual.localhost/media?${q.toString()}`;
}

function mediaFileName(src) {
  const clean = String(src || '').split(/[?#]/)[0];
  const base = clean.split(/[\\/]/).pop() || clean;
  try {
    return decodeURIComponent(base);
  } catch (_) {
    return base;
  }
}

function mediaFormatBadge(src, kind) {
  const clean = String(src || '').split(/[?#]/)[0];
  const ext = (clean.match(/\.([a-zA-Z0-9]+)$/) || [])[1];
  const upper = ext ? ext.toUpperCase() : '';
  const suffix = t(kind === 'video' ? 'videoKind' : 'audioKind');
  return upper ? `${upper} · ${suffix}` : suffix;
}

const AUDIO_WAVE_IC = '<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M4 10v4"/><path d="M8 7v10"/><path d="M12 4v16"/><path d="M16 7v10"/><path d="M20 10v4"/></svg>';
const VIDEO_PLAY_IC = '<svg viewBox="0 0 24 24" width="20" height="20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2" y="4" width="20" height="16" rx="3"/><polygon points="10 9 16 12 10 15 10 9" fill="currentColor" stroke="none"/></svg>';

function hydrateVisuals(root) {
  if (!root) return;
  const detailSid = (S.detail && S.detail.sessionId) || '';
  const workspacePath = (S.detail && S.detail.workspacePath) || '';

  for (const box of $$('.visual-box:not([data-visual-ready])', root)) {
    box.dataset.visualReady = '1';
    const mdHost = box.closest('[data-session-id]');
    const sid = (mdHost && mdHost.dataset.sessionId) || detailSid;
    const kind = box.dataset.visualKind || 'orca';
    const file = box.dataset.visualFile || '';
    const src = box.dataset.visualSrc || '';
    const title = box.dataset.visualTitle || t('visualTitle');
    const vid = `vis-${++visualSeq}`;
    box.dataset.sessionId = sid;
    const url = buildVisualUrl({ kind, sessionId: sid, file, src, theme: S.theme, vid });

    box.innerHTML =
      `<div class="visual-head">` +
      `<span class="visual-title any">${esc(title)}</span>` +
      `<div class="visual-actions">` +
      `<button class="btn sm quiet" data-visual-expand type="button">${esc(t('visualExpand'))}</button>` +
      `<button class="btn sm quiet" data-visual-browser type="button">${esc(t('visualOpenBrowser'))}</button>` +
      `</div></div>` +
      `<iframe class="visual-frame" data-vid="${esc(vid)}" src="${esc(url)}" sandbox="allow-scripts" loading="lazy" title="${esc(title)}"></iframe>`;
  }

  for (const box of $$('.chat-media[data-local-media]:not([data-media-ready])', root)) {
    box.dataset.mediaReady = '1';
    const mdHost = box.closest('[data-session-id]');
    const sid = (mdHost && mdHost.dataset.sessionId) || detailSid;
    const kind = box.dataset.localMedia === 'video' ? 'video' : 'audio';
    const src = box.dataset.mediaSrc || '';
    const alt = box.dataset.mediaTitle || '';
    if (!src) continue;
    const fileName = mediaFileName(src);
    const title = fileName || alt || t(kind === 'video' ? 'videoKind' : 'audioKind');
    const sub = mediaFormatBadge(src, kind);
    const url = buildMediaUrl({ src, sessionId: sid, workspacePath });
    const isRemote = /^(https?:\/\/|data:)/i.test(src);
    const revealBtn = !isRemote
      ? `<button class="icon-btn media-reveal" data-reveal-local-file="${esc(src)}" data-session-id="${esc(sid)}" title="${esc(t('revealFile'))}" aria-label="${esc(t('revealFile'))}" type="button">${IC.folder}</button>`
      : '';
    const playerTag = kind === 'video'
      ? `<video class="media-el video-el" controls preload="metadata" playsinline src="${esc(url)}"></video>`
      : `<audio class="media-el audio-el" controls preload="metadata" src="${esc(url)}"></audio>`;
    box.innerHTML =
      `<div class="media-head">` +
      `<span class="media-ic">${kind === 'video' ? VIDEO_PLAY_IC : AUDIO_WAVE_IC}</span>` +
      `<div class="media-meta"><b dir="ltr" title="${esc(alt || fileName)}">${esc(title)}</b><small>${esc(sub)}</small></div>` +
      `${revealBtn}</div>` +
      `${playerTag}<div class="media-err" hidden>${esc(t('mediaUnavailable'))}</div>`;
    const el = $('.media-el', box);
    if (el) {
      el.addEventListener('error', () => {
        el.hidden = true;
        const err = $('.media-err', box);
        if (err) err.hidden = false;
      });
    }
  }

  for (const wrap of $$('.chat-img-wrap[data-local-img]:not([data-img-ready])', root)) {
    wrap.dataset.imgReady = '1';
    const mdHost = wrap.closest('[data-session-id]');
    const sid = (mdHost && mdHost.dataset.sessionId) || detailSid;
    const src = wrap.dataset.localImg || '';
    const img = $('img', wrap);
    if (!img || !src) continue;
    const key = `${sid}|${workspacePath}|${src}`;
    if (localImageCache.has(key)) {
      const hit = localImageCache.get(key);
      if (hit) img.src = hit;
      else wrap.classList.add('img-broken');
      continue;
    }
    invoke('read_chat_image', { sessionId: sid || null, src, workspacePath: workspacePath || null })
      .then((res) => {
        const dataUrl = res && res.dataUrl;
        localImageCache.set(key, dataUrl || '');
        if (dataUrl && img.isConnected) img.src = dataUrl;
        else if (wrap.isConnected) wrap.classList.add('img-broken');
      })
      .catch(() => {
        localImageCache.set(key, '');
        if (wrap.isConnected) wrap.classList.add('img-broken');
      });
  }
}

function syncVisualThemes(theme) {
  const mode = theme === 'light' ? 'light' : 'dark';
  for (const frame of $$('iframe.visual-frame')) {
    try {
      frame.contentWindow && frame.contentWindow.postMessage({ type: 'orca-theme', theme: mode }, '*');
    } catch (_) {}
  }
}

function openVisualModal(box) {
  if (!box) return;
  const kind = box.dataset.visualKind || 'orca';
  const file = box.dataset.visualFile || '';
  const src = box.dataset.visualSrc || '';
  const sid = box.dataset.sessionId || (S.detail && S.detail.sessionId) || '';
  const title = box.dataset.visualTitle || t('visualTitle');
  const vid = `vis-modal-${++visualSeq}`;
  const url = buildVisualUrl({ kind, sessionId: sid, file, src, theme: S.theme, vid });

  const dlg = document.createElement('dialog');
  dlg.className = 'visual-modal';
  dlg.innerHTML =
    `<header class="visual-modal-head">` +
    `<strong class="any">${esc(title)}</strong>` +
    `<div class="row">` +
    `<button class="btn sm quiet" data-modal-browser type="button">${esc(t('visualOpenBrowser'))}</button>` +
    `<button class="btn sm" data-modal-close type="button">${esc(t('visualClose'))}</button>` +
    `</div></header>` +
    `<iframe class="visual-frame visual-modal-frame" data-vid="${esc(vid)}" src="${esc(url)}" sandbox="allow-scripts" title="${esc(title)}"></iframe>`;
  document.body.appendChild(dlg);
  dlg.addEventListener('close', () => dlg.remove());
  dlg.addEventListener('click', (ev) => {
    if (ev.target === dlg || ev.target.closest('[data-modal-close]')) dlg.close();
    else if (ev.target.closest('[data-modal-browser]')) {
      attempt(() => invoke('open_visual_in_browser', { kind, sessionId: sid || null, file: file || null, src: src || null }));
    }
  });
  dlg.showModal();
}

function openImageLightbox(imgEl) {
  if (!imgEl || !imgEl.src) return;
  const dlg = document.createElement('dialog');
  dlg.className = 'img-modal';
  dlg.innerHTML =
    `<div class="img-modal-bar"><button class="btn sm" data-modal-close type="button">${esc(t('visualClose'))}</button></div>` +
    `<img src="${esc(imgEl.src)}" alt="${esc(imgEl.alt || '')}">`;
  document.body.appendChild(dlg);
  dlg.addEventListener('close', () => dlg.remove());
  dlg.addEventListener('click', (ev) => {
    if (ev.target === dlg || ev.target.closest('[data-modal-close]')) dlg.close();
  });
  dlg.showModal();
}

window.addEventListener('message', (ev) => {
  const data = ev && ev.data;
  if (!data || data.type !== 'orca-visual-height' || !data.id) return;
  const h = Number(data.height);
  if (!Number.isFinite(h) || h < 40) return;
  const frame = $(`iframe.visual-frame[data-vid="${CSS.escape(String(data.id))}"]`);
  if (!frame || frame.classList.contains('visual-modal-frame')) return;
  const clamped = Math.max(140, Math.min(760, Math.ceil(h) + 8));
  frame.style.height = `${clamped}px`;
});

function syncJump() {
  const box = $('#messages');
  if (box) $('#jump').hidden = box.scrollHeight - box.scrollTop - box.clientHeight < 240;
}

/* ---------- The line above the box: what is happening, and the next step ---------- */
const act = (name, label, cls, extra) => `<button class="btn sm ${cls || ''}" data-act="${name}" data-focus="${name}" ${extra || ''} type="button">${esc(label)}</button>`;
const since = (ms) => (ms ? `<time data-since="${Number(ms)}">${fmtElapsed(Date.now() - ms)}</time>` : '');
const toolLine = (a) => (a && (a.tool || a.detail) ? `<span class="tool">${esc([a.tool, a.detail].filter(Boolean).join(' · ').slice(0, 90))}</span>` : '');

function statusHtml() {
  const d = S.detail;
  const w = d.workflow || {};
  if (!d.directCodex && S.state && orcaStarting() && (d.offline || !orcaUp())) return `<span class="spin s"></span><p>${esc(t('orcaOpening'))}</p>`;
  if (d.offline || S.detailMisses >= 3 || (!d.directCodex && S.state && !orcaUp())) {
    return `<span class="dot bad"></span><p>${esc(t('orcaLost'))}</p>${act('start-headless', t('startOrca'), 'primary', S.engineBusy ? 'disabled' : '')}`;
  }
  if (S.stopping.has(S.currentId)) return `<span class="spin s"></span><p>${esc(t('stopping'))}</p>`;
  if ((d.pendingPrompts || []).length) return `<span class="dot warn"></span><p>${esc(t('answerAbove'))}</p>`;
  if (isWorking()) {
    if (!d.isRoom) {
      const name = agentName(d.working ? d.agent : S.sel.agent || d.agent);
      return `<span class="spin s live"></span><p>${esc(d.working ? t('agentWorking', name) : t('sendingTo', name))} ${toolLine(d.activity)}</p>`;
    }
    const busy = d.participants.filter((p) => p.working);
    const stage = isTogether() && w.active ? `${t('stage_' + w.stage)}: ` : '';
    const started = w.stepStartedAt || Math.min(...busy.map((p) => p.turnStartedAt || Infinity));
    const who = joinNames(busy.map((p) => `<bdi>${esc(p.name)} ${toolLine(p.activity)}</bdi>`));
    return `<span class="spin s live"></span><p>${esc(stage)}${who || esc(t('sending'))}</p>${since(Number.isFinite(started) ? started : 0)}`;
  }
  if (w.waitingReset) {
    return `<span class="dot warn"></span><p>${esc(t('waitingReset', w.resumeAgentName || '', fmtReset(w.resumeAt)))}</p>${act('stop', t('dontWait'))}`;
  }
  if (d.isRoom && w.canContinue) {
    return `<span class="dot warn"></span><p>${esc(t('roomStoppedEarly'))}</p>${act('room-execute', t('continueWork'), 'primary')}${w.canReview ? act('room-review', t('reviewAgain')) : ''}`;
  }
  if (d.isRoom && w.canReview) {
    return `<span class="dot warn"></span><p>${esc(t(w.stage === 'unresolved' ? 'notesOpen' : 'notReviewed'))}</p>${act('room-review', t('reviewAgain'), 'primary')}`;
  }
  if (isTogether() && (d.items || []).some((x) => x.role === 'assistant')) {
    if (w.openPlan && isTeam()) {
      return `<p>${esc(t('planOpen'))}</p>${act('room-discuss', t('reviewPlanAgain'), 'quiet')}${act('room-execute', t('approvePlan'), 'primary')}`;
    }
    const lead = isTeam() ? d.participants.find((p) => p.role === 'lead') || d.participants[0] : d.participants.find((p) => p.agent === w.chosen);
    const go = act('room-execute', lead ? t('letExecute', lead.name) : t('chooseAndExecute'), w.awaitingUser ? 'primary' : 'quiet');
    return `<p>${w.awaitingUser ? esc(t(isTeam() ? 'planReady' : 'planChosen')) : ''}</p>${act('room-discuss', t('discussMore'), 'quiet')}${go}`;
  }
  const rule = autoRule();
  if (rule && rule.status === 'waiting_reset') {
    return `<span class="dot warn"></span><p>${esc(t('waitingReset', agentName(rule.resumeAgent || d.agent), fmtReset(rule.resumeAt)))}</p>${act('clear-auto', t('dontWait'))}`;
  }
  if (S.sel.touched && S.sel.agent !== d.agent) {
    return `<p>${esc(t('willSwitch', agentName(S.sel.agent)))}</p>${act('cancel-handoff', t('cancel'), 'quiet')}`;
  }
  if (d.state === 'limit') {
    const msg = d.directCodex ? t('limitNowDirect', agentName(d.agent), fmtReset(d.limitResetsAt)) : t('limitNow', agentName(d.agent), fmtReset(d.limitResetsAt));
    return `<span class="dot bad"></span><p>${esc(msg)}</p><button class="btn sm primary" data-pop="auto" data-focus="auto-now" type="button">${esc(t('continueAfter'))}</button>`;
  }
  if (d.state === 'error') return `<span class="dot bad"></span><p>${esc(t('turnBroke'))}</p>${act('reuse-last', t('reuseLast'))}`;
  return '';
}

function renderStatus() {
  if ($('#status')) paint($('#status'), statusHtml());
}

/* ---------- Writing box ---------- */
function renderComposer() {
  const d = S.detail;
  const dock = $('#dock');
  dock.hidden = false;
  if (!d.live) {
    paint(
      $('#composerSlot'),
      `<div class="notice"><p class="grow">${esc(t('archiveNote'))}</p><button class="btn sm primary" data-act="continue-archive" type="button">${esc(t('continueNew'))}</button></div>`
    );
    $('#status').hidden = true;
    return;
  }
  if (!$('#field')) {
    $('#composerSlot').innerHTML = composerHtml(t(d.isRoom ? 'roomPlaceholder' : 'chatPlaceholder'));
    wireComposer();
    $('#field').focus();
  }
  paint(
    $('#queue'),
    (d.queuedMessages || [])
      .map(
        (q) =>
          `<div><small>${esc(t('queued'))}</small><span class="any" title="${esc(q.text)}">${esc(q.text)}</span>` +
          `<button class="btn sm quiet" data-send-queued="${esc(q.id)}" title="${esc(t('sendQueuedHint'))}" type="button">${esc(t('sendQueued'))}</button>` +
          `<button class="icon-btn" data-unqueue="${esc(q.id)}" title="${esc(t('removeQueued'))}" aria-label="${esc(t('removeQueued'))}" type="button">${IC.x}</button></div>`
      )
      .join('')
  );
  renderTools();
  syncSend();
}

function renderTools() {
  const d = S.detail;
  if (!d || !d.live || !$('#tools')) return;
  if (d.isRoom) {
    const named = mentionedIn($('#field') ? $('#field').value : '', d.participants);
    const everyone = d.participants.filter((p) => p.active).length;
    const to = named.length ? t('toNamed', joinNames(named.map((p) => p.name))) : t(isTogether() ? 'toTeam' : 'toMembers', everyone);
    paint($('#tools'), `<button class="to" data-act="mention" type="button" title="${esc(t('mentionHint'))}">@</button><span class="hint">${esc(to)}</span>`);
    return;
  }
  if (!S.sel.touched) S.sel = { agent: d.agent, model: d.model || '', effort: d.effort || '', touched: false };
  if (d.directCodex) {
    paint($('#tools'), `<span class="hint">${esc(d.agentName || 'Codex')} · ${esc(t('directCodexTag'))}</span>${modelPickers(S.sel, 'chat')}`);
    const before = S.models.codex;
    ensureModels('codex').then((now) => {
      if (now !== before) renderTools();
    });
    return;
  }
  const agents = shownAgents(S.sel.agent).map(
    (a) => `<option value="${esc(a.id)}"${a.id === S.sel.agent ? ' selected' : ''}${a.available ? '' : ' disabled'}>${esc(a.name)}</option>`
  );
  if (!agents.length) agents.push(option(d.agent, agentName(d.agent), true));
  paint($('#tools'), `<select class="sel plain" id="chatAgent" data-focus="chatAgent" aria-label="${esc(t('agent'))}">${agents.join('')}</select>${modelPickers(S.sel, 'chat')}`);
  const before = S.models[S.sel.agent];
  ensureModels(S.sel.agent).then((now) => {
    if (now !== before) renderTools();
  });
}

function syncSend() {
  const field = $('#field');
  if (!field) return;
  const mic = micHere();
  const hasAtt = currentAttachments().length > 0;
  const hasQuote = !!(S.quotes[chatKey()] && S.quotes[chatKey()].text);
  const empty = !field.value.trim() && !hasAtt && !hasQuote && !mic;
  const direct = S.mode === 'chat' && !!(S.detail && S.detail.directCodex);
  const working = S.mode === 'chat' && isWorking();
  const off = empty || S.starting || (direct && working) || (!direct && S.state && !orcaUp());
  const stop = working && !S.stopping.has(S.currentId) ? act('stop', t('stop'), 'danger') : '';
  const label = t(mic ? 'sendVoice' : S.mode === 'new' ? 'start' : working ? 'sendWhileWorking' : 'send');
  const spin = S.starting || (mic && S.hex.sendAfter);
  paint(
    $('#sendSlot'),
    `${stop}<button class="send" data-act="send" data-focus="send" title="${esc(label)}" aria-label="${esc(label)}"${off || spin ? ' disabled' : ''} type="button">${spin ? '<span class="spin s"></span>' : IC.up}</button>`
  );
}

function renderChat(toEnd) {
  if (S.mode !== 'chat' || !S.detail) return;
  renderHead();
  renderMembers();
  renderFindBar();
  renderFilesDrawer();
  renderComposer();
  renderStatus();
  renderMessages(toEnd);
}

/* ---------- Actions ---------- */
async function sendMessage() {
  const id = S.currentId;
  const d = S.detail;
  const field = $('#field');
  const rawText = field ? field.value.trim() : '';
  const savedQuote = S.quotes[id] || null;
  const text = composeWithQuote(rawText, id);
  const atts = currentAttachments(id).slice();
  const attPaths = atts.map((a) => a.path);
  if (!d || !d.live || (!text && !attPaths.length)) return;
  if (d.directCodex && isWorking()) return;
  if (!d.directCodex && !orcaUp()) return toast(t('errOrcaDown'), true);
  field.value = '';
  field.dispatchEvent(new Event('input'));
  delete S.quotes[id];
  delete S.attachments[id];
  renderQuoteBar();
  renderAttachments();
  clearTimeout(saveDraft.timer);
  const previewText = text || atts.map((a) => a.name).join(', ');
  const entry = addPending(id, previewText, countOf(d.items, previewText) + pendingHere().filter((p) => sameText(p.text, previewText)).length);
  entry.sending = true;
  const other = !d.working && busyInFolder(d.workspacePath, id);
  if (other) toast(t('folderBusyBody', other.title || ''), true);
  const sel = S.sel;
  const sendModel = d.directCodex ? (sel.touched ? sel.model || null : null) : sel.model || null;
  const sendEffort = d.directCodex ? (sel.touched ? sel.effort || null : null) : sel.effort || null;
  renderChat(true);
  try {
    const res = d.isRoom
      ? await invoke('send_room_message', { roomId: id, text, targetAgents: null, attachments: attPaths.length ? attPaths : null })
      : await invoke('send_message', { id, text, agent: sel.agent || d.agent, model: sendModel, effort: sendEffort, attachments: attPaths.length ? attPaths : null });
    entry.sending = false;
    entry.at = Date.now();
    showWarnings(res || {});
    if (sel === S.sel) S.sel.touched = false;
    Memo.set('drafts', S.drafts);
  } catch (err) {
    dropPending(id, entry);
    if (rawText) putInBox(id, rawText);
    if (savedQuote) S.quotes[id] = savedQuote;
    if (atts.length) S.attachments[id] = atts;
    renderQuoteBar();
    renderAttachments();
    syncSend();
    toast(friendlyError(err), true);
  }
  if (S.currentId === id) {
    await reloadDetail();
    renderChat();
  }
  refreshSessions(false);
}

async function stopChat() {
  const id = S.currentId;
  if (S.stopping.has(id)) return;
  S.stopping.add(id);
  renderStatus();
  syncSend();
  const res = await attempt(() => invoke('cancel_chat', { id }));
  S.stopping.delete(id);
  if (res) {
    S.pending[id] = [];
    if (res.dropped && res.dropped.length) {
      putInBox(id, res.dropped.join('\n\n'));
      toast(t('queueReturned'));
    }
    if (res.stillRunning && res.stillRunning.length) toast(t('stillRunning', joinNames(res.stillRunning.map(agentName))), true);
    else if (res.ok === false) toast(t('stillRunning', agentName(S.detail && S.detail.agent)), true);
  }
  if (S.currentId === id) {
    await reloadDetail();
    renderChat();
  }
  refreshSessions(false);
}

async function roomCommand(cmd, button) {
  if (await attempt(() => invoke(cmd, { roomId: S.currentId }), button)) await reloadDetail();
}

function renameChat() {
  const title = $('#chatTitle');
  if (!title || !S.detail.live || S.detail.directCodex || $('input', title)) return;
  const id = S.currentId;
  const old = S.detail.title || '';
  title.innerHTML = '<input dir="auto">';
  const input = $('input', title);
  input.value = old;
  input.setAttribute('aria-label', t('rename'));
  input.focus();
  input.select();
  let done = false;
  const finish = async (save) => {
    if (done) return;
    done = true;
    const name = input.value.trim();
    const changed = save && name && name !== old;
    input.remove();
    $('#chatHead')._html = null;
    if (S.currentId === id) {
      if (changed) S.detail.title = name;
      renderHead();
    }
    if (changed) {
      await attempt(() => invoke('rename_chat', { id, title: name }));
      if (S.currentId === id) reloadDetail();
      refreshSessions(false);
    }
  };
  input.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter' && !e.isComposing) finish(true);
    else if (e.key === 'Escape') finish(false);
  });
  input.addEventListener('blur', () => finish(true));
}

/* ---------- In-chat search, Quote, Branch, and Changed-Files Drawer ---------- */
function toggleChatSearch(forceOpen) {
  if (S.mode !== 'chat') return;
  const next = forceOpen === true ? true : !S.chatSearch.open;
  S.chatSearch.open = next;
  if (!next) {
    S.chatSearch.query = '';
    S.chatSearch.matches = [];
    S.chatSearch.index = 0;
    clearSearchHighlights();
  }
  renderHead();
  renderFindBar();
  if (next) {
    const inp = $('#findInput');
    if (inp) {
      inp.focus();
      inp.select();
    }
  }
}

function renderFindBar() {
  const bar = $('#findBar');
  if (!bar) return;
  if (!S.chatSearch.open) {
    bar.hidden = true;
    return;
  }
  bar.hidden = false;
  const count = S.chatSearch.matches.length;
  const q = S.chatSearch.query.trim();
  const status = !q ? '' : count ? `${S.chatSearch.index + 1} / ${count}` : t('findNoMatch');
  if (!$('#findInput', bar)) {
    bar.innerHTML =
      `<span class="find-ic">${IC.search}</span>` +
      `<input id="findInput" class="any" type="search" autocomplete="off" spellcheck="false" placeholder="${esc(t('findPlaceholder'))}" value="${esc(S.chatSearch.query)}">` +
      `<span class="find-count" id="findCount">${esc(status)}</span>` +
      `<button class="icon-btn" data-act="find-prev" title="${esc(t('findPrev'))}" aria-label="${esc(t('findPrev'))}" type="button">${IC.prev}</button>` +
      `<button class="icon-btn" data-act="find-next" title="${esc(t('findNext'))}" aria-label="${esc(t('findNext'))}" type="button">${IC.down}</button>` +
      `<button class="btn sm quiet" data-pop="my-msgs" title="${esc(t('jumpMyMsgs'))}" type="button">${IC.list} <span>${esc(t('jumpMyMsgs'))}</span></button>` +
      `<button class="icon-btn" data-act="close-search" title="${esc(t('visualClose'))}" aria-label="${esc(t('visualClose'))}" type="button">${IC.x}</button>`;
    const inp = $('#findInput', bar);
    inp.addEventListener('input', () => {
      S.chatSearch.query = inp.value;
      S.chatSearch.index = 0;
      runChatSearch(true);
    });
    inp.addEventListener('keydown', (e) => {
      if (e.key === 'Enter') {
        e.preventDefault();
        stepChatSearch(e.shiftKey ? -1 : 1);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        toggleChatSearch(false);
      }
    });
  } else {
    const cntEl = $('#findCount', bar);
    if (cntEl) cntEl.textContent = status;
  }
}

function clearSearchHighlights() {
  const root = $('#msgs');
  if (!root) return;
  for (const m of $$('mark.find-hit', root)) {
    const parent = m.parentNode;
    if (!parent) continue;
    parent.replaceChild(document.createTextNode(m.textContent || ''), m);
    parent.normalize();
  }
}

function runChatSearch(jumpToCurrent) {
  clearSearchHighlights();
  const root = $('#msgs');
  const q = S.chatSearch.query.trim();
  if (!root || !q) {
    S.chatSearch.matches = [];
    S.chatSearch.index = 0;
    renderFindBar();
    return;
  }
  const low = q.toLowerCase();
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes = [];
  let n;
  while ((n = walker.nextNode())) {
    if (!n.nodeValue || !n.parentElement) continue;
    if (n.parentElement.closest('button, time, .msg-acts, .me-meta')) continue;
    if (n.nodeValue.toLowerCase().includes(low)) nodes.push(n);
  }
  const marks = [];
  for (const node of nodes) {
    const text = node.nodeValue;
    const textLow = text.toLowerCase();
    const frag = document.createDocumentFragment();
    let pos = 0;
    while (true) {
      const hit = textLow.indexOf(low, pos);
      if (hit < 0) break;
      if (hit > pos) frag.appendChild(document.createTextNode(text.slice(pos, hit)));
      const mk = document.createElement('mark');
      mk.className = 'find-hit';
      mk.textContent = text.slice(hit, hit + q.length);
      frag.appendChild(mk);
      marks.push(mk);
      pos = hit + q.length;
    }
    if (pos < text.length) frag.appendChild(document.createTextNode(text.slice(pos)));
    if (node.parentNode) node.parentNode.replaceChild(frag, node);
  }
  S.chatSearch.matches = marks;
  if (!marks.length) S.chatSearch.index = 0;
  else S.chatSearch.index = Math.min(S.chatSearch.index, marks.length - 1);
  if (marks.length) {
    const cur = marks[S.chatSearch.index];
    cur.classList.add('find-cur');
    if (jumpToCurrent) cur.scrollIntoView({ behavior: 'smooth', block: 'center' });
  }
  renderFindBar();
}

function stepChatSearch(delta) {
  const list = S.chatSearch.matches;
  if (!list.length) return;
  if (list[S.chatSearch.index]) list[S.chatSearch.index].classList.remove('find-cur');
  S.chatSearch.index = (S.chatSearch.index + delta + list.length) % list.length;
  const cur = list[S.chatSearch.index];
  cur.classList.add('find-cur');
  cur.scrollIntoView({ behavior: 'smooth', block: 'center' });
  renderFindBar();
}

function jumpToMessageIndex(idx) {
  closePopover();
  const node = $(`[data-msg-idx="${idx}"]`, $('#msgs'));
  if (!node) return;
  node.scrollIntoView({ behavior: 'smooth', block: 'center' });
  node.classList.add('msg-flash');
  setTimeout(() => node.classList.remove('msg-flash'), 1200);
}

/* ---------- Quote selection & message ---------- */
let pendingSelectionQuote = null;

function hideSelectionQuote() {
  const pop = $('#selQuotePop');
  if (pop) pop.hidden = true;
  pendingSelectionQuote = null;
}

function updateSelectionQuotePill() {
  const pop = $('#selQuotePop');
  const stream = $('.stream');
  if (!pop || !stream || !S.detail || !S.detail.live) return hideSelectionQuote();
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed || !sel.rangeCount) return hideSelectionQuote();
  const text = sel.toString().trim();
  if (text.length < 2) return hideSelectionQuote();
  const range = sel.getRangeAt(0);
  const host = range.commonAncestorContainer.nodeType === 1
    ? range.commonAncestorContainer
    : range.commonAncestorContainer.parentElement;
  const said = host && host.closest && host.closest('.said');
  if (!said || !$('#msgs').contains(said)) return hideSelectionQuote();
  const rect = range.getBoundingClientRect();
  const sRect = stream.getBoundingClientRect();
  if (!rect.width && !rect.height) return hideSelectionQuote();
  const authorEl = $('header b', said);
  pendingSelectionQuote = { text: text.slice(0, 600), author: authorEl ? authorEl.textContent : '' };
  pop.hidden = false;
  const left = Math.max(12, Math.min(sRect.width - 110, rect.left - sRect.left + rect.width / 2 - 44));
  const top = Math.max(8, rect.top - sRect.top - 36);
  pop.style.left = `${Math.round(left)}px`;
  pop.style.top = `${Math.round(top)}px`;
}

function setQuoteForCurrent(text, author) {
  const clean = String(text || '').trim().slice(0, 600);
  if (!clean) return;
  S.quotes[chatKey()] = { text: clean, author: author || '' };
  renderQuoteBar();
  syncSend();
  const f = $('#field');
  if (f) f.focus();
}

function quoteCurrentSelection() {
  if (!pendingSelectionQuote) return;
  const q = pendingSelectionQuote;
  hideSelectionQuote();
  const sel = window.getSelection();
  if (sel) sel.removeAllRanges();
  setQuoteForCurrent(q.text, q.author);
}

/* ---------- Branch / fork conversation from an older message ---------- */
function branchFromMessage(msgIdx) {
  const d = S.detail;
  if (!d || !Array.isArray(d.items)) return;
  const slice = d.items
    .slice(0, Number(msgIdx) + 1)
    .filter((it) => it && it.type === 'message' && String(it.text || '').trim())
    .slice(-8);
  const lines = [];
  if (d.title) lines.push(`Branched from: ${d.title}`);
  for (const m of slice) {
    const who = m.role === 'user' ? 'User' : (m.agentName || agentName(m.agent || d.agent) || 'Assistant');
    const body = String(m.text || '').trim().replace(/\s+/g, ' ').slice(0, 420);
    lines.push(`[${who}]: ${body}`);
  }
  const prompt = `Branch from this checkpoint of our previous conversation (ignore anything that came after it):\n\n${lines.join('\n')}\n\nNew direction: `;
  if (d.workspacePath) S.workspace = d.workspacePath;
  const a = installedAgents().find((x) => x.available && agentKey(x.id) === agentKey(d.agent));
  if (a) S.picked = [{ agent: a.id, model: '', effort: '', role: 'lead' }];
  saveDraft('new', prompt);
  showHome(true);
  toast(t('branchStarted'));
}

/* ---------- Session Changed-Files Drawer ---------- */
function toggleFilesDrawer() {
  if (S.mode !== 'chat') return;
  S.filesDrawer.open = !S.filesDrawer.open;
  renderHead();
  renderFilesDrawer();
  if (S.filesDrawer.open) loadSessionFiles();
}

async function loadSessionFiles() {
  const id = S.currentId;
  if (!id) return;
  S.filesDrawer.loading = true;
  renderFilesDrawer();
  const data = await attempt(() => invoke('get_session_files', { id }));
  if (S.currentId !== id) return;
  S.filesDrawer.loading = false;
  if (data) S.filesDrawer.data = data;
  renderFilesDrawer();
}

function renderFilesDrawer() {
  const el = $('#filesDrawer');
  if (!el) return;
  if (!S.filesDrawer.open) {
    el.hidden = true;
    return;
  }
  el.hidden = false;
  const data = S.filesDrawer.data;
  const loading = S.filesDrawer.loading;
  const files = (data && data.files) || [];
  let body = '';
  if (loading && !data) {
    body = `<div class="files-empty"><span class="spin s"></span></div>`;
  } else if (data && !data.isGitRepo && !files.length) {
    body = `<p class="files-empty">${esc(t('filesNotGit'))}</p>`;
  } else if (!files.length) {
    body = `<p class="files-empty">${esc(t('filesEmpty'))}</p>`;
  } else {
    body = `<div class="files-list">${files
      .map((f) => {
        const badge = t('fileStatus_' + f.status) || f.status;
        const stat = (f.added || f.removed)
          ? `<small class="file-stat" dir="ltr"><i class="add">+${f.added}</i> <i class="del">-${f.removed}</i></small>`
          : '';
        return (
          `<div class="file-row">` +
          `<button class="file-open" data-preview-file="${esc(f.relativePath)}" title="${esc(f.relativePath)}" type="button">` +
          `<span class="file-badge st-${esc(f.status)}">${esc(badge)}</span>` +
          `<span class="file-path" dir="ltr"><b>${esc(f.name)}</b><small>${esc(f.relativePath)}</small></span>${stat}</button>` +
          `<button class="icon-btn" data-reveal-file="${esc(f.path)}" title="${esc(t('revealFile'))}" aria-label="${esc(t('revealFile'))}" type="button">${IC.ext}</button></div>`
        );
      })
      .join('')}</div>`;
  }
  const wsPath = (data && data.workspacePath) || (S.detail && S.detail.workspacePath) || '';
  paint(
    el,
    `<header class="files-head"><strong>${esc(t('filesTitle'))}</strong>` +
    `<div class="row">` +
    (wsPath ? `<button class="icon-btn" data-act="open-workspace-folder" title="${esc(t('openFolder'))}" aria-label="${esc(t('openFolder'))}" type="button">${IC.folder}</button>` : '') +
    `<button class="icon-btn${loading ? ' is-spinning' : ''}" data-act="refresh-files" title="${esc(t('refreshChat'))}" aria-label="${esc(t('refreshChat'))}" type="button">${IC.refresh}</button>` +
    `<button class="icon-btn" data-act="close-files" title="${esc(t('visualClose'))}" aria-label="${esc(t('visualClose'))}" type="button">${IC.x}</button>` +
    `</div></header>${body}`
  );
}

async function openFilePreviewModal(relPath) {
  const id = S.currentId;
  if (!id || !relPath) return;
  const res = await attempt(() => invoke('read_session_file', { id, path: relPath }));
  if (!res) return;
  if (res.isImage && res.dataUrl) {
    const img = document.createElement('img');
    img.src = res.dataUrl;
    img.alt = res.name || relPath;
    return openImageLightbox(img);
  }
  const dlg = document.createElement('dialog');
  dlg.className = 'visual-modal file-preview-modal';
  const body = res.isBinary
    ? `<p class="files-empty">${esc(t('fileBinary'))}</p>`
    : (res.diff ? `<div class="file-sec"><h4>${esc(t('fileDiff'))}</h4><pre class="diff-pre">${esc(res.diff)}</pre></div>` : '') +
      `<div class="file-sec"><h4>${esc(t('filePreview'))}${res.truncated ? ` · <small>${esc(t('fileTruncated'))}</small>` : ''}</h4><pre class="diff-pre">${esc(res.content || '')}</pre></div>`;
  dlg.innerHTML =
    `<header class="visual-modal-head">` +
    `<strong dir="ltr">${esc(res.relativePath || relPath)}</strong>` +
    `<div class="row">` +
    (res.path ? `<button class="btn sm quiet" data-reveal-file="${esc(res.path)}" type="button">${IC.ext} ${esc(t('revealFile'))}</button>` : '') +
    `<button class="btn sm" data-modal-close type="button">${esc(t('visualClose'))}</button>` +
    `</div></header><div class="file-preview-body">${body}</div>`;
  document.body.appendChild(dlg);
  dlg.addEventListener('close', () => dlg.remove());
  dlg.addEventListener('click', (ev) => {
    if (ev.target === dlg || ev.target.closest('[data-modal-close]')) dlg.close();
  });
  dlg.showModal();
}
