'use strict';

/* Small floating panels. Each entry in PANELS returns the panel's HTML; `draft` holds unsaved choices. */

function closePopover() {
  if (!S.popover) return;
  const anchor = S.popover.anchor;
  S.popover = null;
  const pop = $('#popover');
  pop.hidden = true;
  pop.classList.remove('folder-pop');
  $('#popBack').hidden = true;
  if (anchor && anchor.isConnected && pop.contains(document.activeElement)) anchor.focus();
}

function openPopover(anchor, kind, arg) {
  if (S.popover && S.popover.kind === kind && S.popover.arg === arg) return closePopover();
  const r = anchor.getBoundingClientRect();
  S.popover = { kind, arg, anchor, rect: { left: r.left, right: r.right, top: r.top, bottom: r.bottom }, chatId: S.currentId, draft: null };
  renderPopover();
}

function positionPopover(p) {
  const pop = $('#popover');
  if (!pop || !p) return;
  const w = pop.offsetWidth;
  const h = pop.offsetHeight;
  const start = S.lang === 'ar' ? p.rect.right - w : p.rect.left;
  const left = Math.min(Math.max(10, start), innerWidth - w - 10);
  const below = p.rect.bottom + 6;
  const top = below + h > innerHeight - 10 ? Math.max(10, p.rect.top - h - 6) : below;
  pop.style.left = `${Math.round(left)}px`;
  pop.style.top = `${Math.round(top)}px`;
}

function renderPopover() {
  const p = S.popover;
  if (!p) return;
  const html = PANELS[p.kind](p);
  if (!html) return closePopover();
  const pop = $('#popover');
  pop.classList.toggle('folder-pop', p.kind === 'folder');
  pop.hidden = false;
  $('#popBack').hidden = false;
  paint(pop, html);
  positionPopover(p);
}

/** Loads an agent's models, then redraws the panel if it is still the same one. */
function modelsForPanel(p, agent) {
  const before = S.models[agent];
  ensureModels(agent).then((now) => {
    if (S.popover === p && now !== before) renderPopover();
  });
}

const tabs = (name, values, current, label) =>
  `<div class="tabs" role="group">${values.map((v) => `<button data-draft="${name}" data-value="${v}" data-focus="${name}-${v}" aria-pressed="${v === current}" type="button">${esc(label(v))}</button>`).join('')}</div>`;
const toggle = (id, label, on, extra) => `<label class="pop-line"><span>${esc(label)}</span><input type="checkbox" data-toggle="${id}" data-focus="${id}" ${extra || ''}${on ? ' checked' : ''}></label>`;
const agentSelect = (agents, current) =>
  `<select class="sel" data-draft-agent data-focus="draft-agent" aria-label="${esc(t('agent'))}">${agents.map((a) => option(a.id, a.name, a.id === current)).join('')}</select>`;

/** Some providers split their limits by model family: "Gemini Models · Weekly". */
function bucketName(b) {
  const minutes = (b.window && b.window.windowMinutes) || 0;
  const family = String(b.name).split(' · ')[0].replace(/\s+models$/i, '');
  return minutes ? `${family} · ${t(minutes < 1440 ? 'session5h' : 'weekly')}` : b.name;
}

const agentToggles = () =>
  installedAgents()
    .map((a) => {
      const on = shownAgents().some((x) => x.id === a.id);
      const last = on && shownAgents().length === 1;
      return `<label class="pop-line"><span class="row">${mark(a.id, 's')} ${esc(a.name)}</span><input type="checkbox" data-toggle="agentShown" data-arg="${esc(a.id)}" data-focus="shown-${esc(a.id)}"${on ? ' checked' : ''}${last ? ' disabled' : ''}></label>`;
    })
    .join('');

const PANELS = {
  agents() {
    return `<h2>${esc(t('shownAgents'))}</h2><p>${esc(t('shownAgentsHint'))}</p><div>${agentToggles()}</div>`;
  },

  limit(p) {
    const pr = S.state.limits.providers.find((x) => x.id === p.arg);
    if (!pr) return '';
    const bar = (label, win) => {
      if (!win || win.usedPercent == null) return '';
      const used = usedOf(win, pr.stale);
      if (used == null) return '';
      return `<div class="lim"><div><span>${esc(label)}</span><b class="${levelOf(used)}">${esc(t('usedOf', used))}</b></div>${meter(used)}${win.resetsAt > Date.now() ? `<small>${esc(t('resets', fmtReset(win.resetsAt)))}</small>` : ''}</div>`;
    };
    const bars = pr.buckets && pr.buckets.length ? pr.buckets.map((b) => bar(bucketName(b), b.window)).join('') : bar(t('session5h'), pr.session) + bar(t('weekly'), pr.weekly);
    const when = pr.id === 'claude' && pr.available && pr.updatedAt > 0 && Number.isFinite(new Date(pr.updatedAt).getTime())
      ? fmtDate(pr.updatedAt, { dateStyle: 'medium', timeStyle: 'short' })
      : '';
    const hint = pr.id === 'claude' ? t('claudeStaleHint') : t('staleHint', pr.name);
    return (
      `<div class="pop-line"><h2>${esc(pr.name)}${pr.plan ? ` · ${esc(pr.plan)}` : ''}</h2><span class="hint">${esc(limitStatus(pr.status))}</span></div>` +
      (when ? `<div class="pop-line"><span>${esc(t('readingTime'))}</span><bdi>${esc(when)}</bdi></div>` : '') +
      `${bars}${pr.stale ? `<p class="hint">${esc(hint)}</p>` : ''}<button class="btn sm quiet" data-act="hide-provider" data-arg="${esc(pr.id)}" type="button">${esc(t('hideLimit'))}</button>`
    );
  },

  mobile(p) {
    if (!p.draft) {
      p.draft = { loaded: false };
      invoke('mobile_status')
        .then((st) => {
          S.mobile = st;
          if (st.enabled && !st.offer) {
            return invoke('mobile_create_offer').then((st2) => {
              S.mobile = st2;
            });
          }
        })
        .then(() => {
          p.draft.loaded = true;
          renderFoot();
          if (S.popover === p) renderPopover();
        })
        .catch(() => {
          p.draft.loaded = true;
          if (S.popover === p) renderPopover();
        });
    }
    const m = S.mobile;
    if (!m) return `<h2>${esc(t('mobileTitle'))}</h2><div class="row"><span class="spin s"></span><p>${esc(t('loading'))}</p></div>`;
    const ts = m.tailscale || {};
    const tsState = !ts.installed
      ? t('mobileTsMissing')
      : ts.running && ts.ip
        ? `${t('mobileTsReady')} · ${ts.ip}`
        : ts.needsLogin
          ? t('mobileTsLogin')
          : t('mobileTsOff');
    const tsCls = ts.running && ts.ip ? 'ok' : ts.installed ? 'warn' : '';
    const offer = m.offer;
    const codeSpaced = offer && offer.code ? `${offer.code.slice(0, 3)} ${offer.code.slice(3)}` : '';
    const qrBlock =
      m.enabled && offer && offer.qrSvg
        ? `<div class="qr-box">${offer.qrSvg}</div>` +
          `<div class="pair-code"><small>${esc(t('mobilePairCode'))}</small><strong dir="ltr">${esc(codeSpaced)}</strong></div>` +
          `<button class="btn sm" data-act="mobile-new-code" type="button">${IC.refresh} ${esc(t('mobileNewCode'))}</button>`
        : m.enabled
          ? `<button class="btn sm primary" data-act="mobile-new-code" type="button">${esc(t('mobileShowQr'))}</button>`
          : '';
    const devices = m.devices || [];
    const devRows = devices.length
      ? devices
          .map(
            (d) =>
              `<div class="pop-line"><span class="grow"><b>${esc(d.name)}</b><br><small class="hint">${esc(relTime(d.lastSeenAt || d.pairedAt))}</small></span>` +
              `<button class="btn sm danger" data-act="mobile-revoke" data-arg="${esc(d.id)}" type="button">${esc(t('mobileRevoke'))}</button></div>`
          )
          .join('')
      : `<p class="hint">${esc(t('mobileNoDevices'))}</p>`;
    const lanText = (m.lanIps || []).join(', ') || '—';
    return (
      `<h2>${esc(t('mobileTitle'))}</h2>` +
      toggle('mobileRemote', t('mobileEnable'), !!m.enabled) +
      (m.bindError ? `<p class="fault">${esc(m.bindError)}</p>` : '') +
      `<div class="pop-line"><span class="row"><span class="dot ${tsCls}"></span><span>Tailscale</span></span><small class="hint" dir="ltr">${esc(tsState)}</small></div>` +
      (ts.installed && !ts.running ? `<button class="btn sm" data-act="mobile-open-ts" type="button">${esc(t('mobileOpenTs'))}</button>` : '') +
      `<div class="pop-line"><span>${esc(t('mobileWifi'))}</span><small class="hint" dir="ltr">${esc(lanText)}</small></div>` +
      (m.enabled ? `<hr>${qrBlock}` : '') +
      `<hr><h3>${esc(t('mobileDevices'))}</h3><div>${devRows}</div>`
    );
  },

  engine() {
    const o = (S.state && S.state.orca) || {};
    const diag = (S.state && S.state.diagnostics) || {};
    const btn = (name, icon, label, cls) => `<button class="${cls || ''}" data-act="${name}" data-focus="${name}"${orcaStarting() ? ' disabled' : ''} type="button">${icon} ${esc(label)}</button>`;
    return (
      `<h2>${esc(t('engineTitle'))}</h2>` +
      `<div><div class="pop-line"><span>${esc(t('version'))}</span><bdi>${esc(o.version || '—')}</bdi></div>` +
      `<div class="pop-line"><span>${esc(t('ramUsage'))}</span><bdi>${o.running && o.ramMb ? `${Math.round(o.ramMb)} MB` : '—'}</bdi></div></div><hr><div class="menu">` +
      (o.running && o.mode === 'headless' ? '' : btn('start-headless', IC.play, t(o.running ? 'switchHeadless' : 'startHeadless'))) +
      (o.running && o.mode === 'desktop' ? '' : btn('start-desktop', IC.ext, t('startDesktop'))) +
      btn('repair-paths', IC.refresh, diag.staleCount ? t('repairPathsN', diag.staleCount) : t('repairPaths')) +
      (diag.lowRamApplied ? '' : btn('apply-lowram', IC.gear, t('lowRamMode'))) +
      (o.running ? btn('stop-orca', IC.stop, t('stopOrca'), 'danger') : '') +
      '</div>'
    );
  },

  settings() {
    const prefs = S.prefs || {};
    const providers = (S.state && S.state.limits && S.state.limits.providers) || [];
    const info = (S.state && S.state.appInfo) || {};
    const ver = info.version || (S.state && S.state.version) || '';
    const built = info.builtAt ? fmtDate(info.builtAt, { dateStyle: 'medium', timeStyle: 'short' }) : '';
    const verBlock = ver
      ? `<div><div class="pop-line"><span>${esc(t('appVersion'))}</span><bdi dir="ltr">${esc(ver)}</bdi></div>` +
        (built ? `<div class="pop-line"><span>${esc(t('buildDate'))}</span><bdi>${esc(built)}</bdi></div>` : '') +
        '</div><hr>'
      : '';
    return (
      `<h2>${esc(t('settingsTitle'))}</h2><div>` +
      toggle('keepInTray', t('keepInTray'), !!prefs.keepInTray) +
      toggle('notifications', t('notifications'), prefs.notifications !== false) +
      `<button class="btn sm quiet" data-act="test-notification" data-focus="test-notification" type="button">${esc(t('testNotification'))}</button>` +
      `</div>${installedAgents().length ? `<hr><h3>${esc(t('shownAgents'))}</h3><div>${agentToggles()}</div>` : ''}${providers.length ? `<hr><h3>${esc(t('shownLimits'))}</h3><div>${inOrder(providers, (x) => x.id).map((x) => toggle('provider', x.name, x.visible, `data-arg="${esc(x.id)}"`)).join('')}</div>` : ''}<hr>` +
      `${verBlock}<button class="btn sm quiet" data-act="refresh-all" type="button">${IC.refresh} ${esc(t('refreshAll'))}</button>`
    );
  },

  folder(p) {
    if (!p.draft) {
      p.draft = { loading: !S.workspaces, query: '', showHidden: false };
      invoke('get_workspaces', { force: false })
        .then((res) => {
          S.workspaces = res;
          if (S.prefs && res) {
            S.prefs.workspaceSourceMode = res.sourceMode || 'all';
            S.prefs.workspaceSourceAgents = res.sourceAgents || [];
          }
          p.draft.loading = false;
          if (S.popover === p) {
            if ($('#folderBody')) {
              renderFolderBody(p);
              renderFolderControls(p);
              positionPopover(p);
            } else {
              renderPopover();
            }
          }
        })
        .catch(() => {
          p.draft.loading = false;
          if (S.popover === p) renderPopover();
        });
    }
    return (
      `<div class="folder-head">` +
      `<h2>${esc(t('folderTitle'))}</h2>` +
      `<button class="btn sm primary folder-browse-btn" data-act="browse-folder" data-focus="browse-folder" type="button">${IC.folderOpen} ${esc(t('browse'))}</button>` +
      `</div>` +
      `<div class="folder-search"><span aria-hidden="true">${IC.search}</span>` +
      `<input id="folderQuery" data-focus="folderQuery" class="any" spellcheck="false" autocomplete="off" placeholder="${esc(t('folderSearchPlaceholder'))}" aria-label="${esc(t('folderSearchPlaceholder'))}" value="${esc(p.draft.query || '')}"></div>` +
      `<div id="folderControls">${folderControlsHtml(p)}</div>` +
      `<div id="folderBody">${folderBodyHtml(p)}</div>`
    );
  },

  'chat-menu'() {
    const d = S.detail;
    if (d.directCodex) {
      return `<div class="menu"><button data-act="continue-archive" type="button">${esc(t('continueNew'))}</button></div>`;
    }
    return (
      `<div class="menu"><button data-act="rename" type="button">${esc(t('rename'))}</button>` +
      (d.isRoom ? `<button class="danger" data-act="delete-room" type="button">${IC.trash} ${esc(t('deleteRoom'))}</button>` : `<button data-act="reveal" type="button">${IC.ext} ${esc(t('openInOrca'))}</button>`) +
      '</div>'
    );
  },

  'my-msgs'() {
    const d = S.detail;
    const mine = (d && d.items ? d.items : [])
      .map((it, idx) => ({ it, idx }))
      .filter(({ it }) => it && it.type === 'message' && it.role === 'user' && String(it.text || '').trim());
    if (!mine.length) return `<h2>${esc(t('jumpMyMsgs'))}</h2><p class="hint">${esc(t('noMyMsgs'))}</p>`;
    return (
      `<h2>${esc(t('jumpMyMsgs'))} (${mine.length})</h2><div class="menu my-msgs-menu">` +
      mine
        .reverse()
        .map(({ it, idx }) => {
          const snippet = String(it.text || '').trim().replace(/\s+/g, ' ').slice(0, 80);
          const tm = it.at ? `<small class="hint">${esc(fmtClock(it.at))}</small>` : '';
          return `<button data-jump-msg="${idx}" type="button"><span class="grow any">${esc(snippet)}</span>${tm}</button>`;
        })
        .join('') +
      '</div>'
    );
  },

  room(p) {
    const d = S.detail;
    if (!p.draft) p.draft = { chainEnabled: d.chainEnabled, deputies: (d.leaderChain || []).slice() };
    const team = d.roomMode === 'team';
    const together = d.roomMode !== 'parallel';
    const lead = d.participants.find((x) => x.role === 'lead') || d.participants[0];
    const others = d.participants.filter((x) => x.agent !== lead.agent);
    const chosen = p.draft.deputies.filter((id) => others.some((x) => x.agent === id));
    const rows = chosen
      .concat(others.map((x) => x.agent).filter((id) => !chosen.includes(id)))
      .map((id) => {
        const at = chosen.indexOf(id);
        return (
          `<div class="order"><input type="checkbox" data-deputy="${esc(id)}" data-focus="dep-${esc(id)}" aria-label="${esc(agentName(id))}"${at >= 0 ? ' checked' : ''}>${mark(id, 's')}<span class="grow">${esc(agentName(id))}</span>` +
          (at > 0 ? `<button class="icon-btn" data-deputy-up="${at}" title="${esc(t('moveUp'))}" aria-label="${esc(t('moveUp'))}" type="button">${svg('<path d="M12 18V6M6.5 11.5L12 6l5.5 5.5"/>', 14)}</button>` : '') +
          '</div>'
        );
      })
      .join('');
    return (
      `<h2>${esc(t('roomSettings'))}</h2>${tabs('mode', ROOM_MODES, d.roomMode, (m) => t('mode_' + m))}<p>${esc(t(MODE_HINT[d.roomMode] || 'directHint'))}</p>` +
      (together ? toggle('autoExecute', t('autoRun'), d.autoExecute) : '') +
      (team && others.length ? toggle('chain', t('chainEnable'), p.draft.chainEnabled) + (p.draft.chainEnabled ? `<h3>${esc(t('chainOrder', lead.name))}</h3><div>${rows}</div>` : '') : '')
    );
  },

  member(p) {
    const d = S.detail;
    const m = d && d.isRoom && d.participants.find((x) => x.agent === p.arg);
    if (!m) return '';
    if (!p.draft) p.draft = { agent: m.agent, model: m.model || '', effort: m.effort || '' };
    modelsForPanel(p, m.agent);
    const changed = p.draft.model !== (m.model || '') || p.draft.effort !== (m.effort || '');
    const lead = isTeam() && m.role === 'lead';
    // Between equals the person can still overrule the vote before the work starts
    const w = d.workflow || {};
    const canGive = isTeam() ? !lead : isTogether() && w.awaitingUser && w.chosen && w.chosen !== m.agent;
    return (
      `<div class="row">${mark(m.agent, 's')}<h2>${esc(m.name)}</h2></div>${modelPickers(p.draft, 'draft')}` +
      `<button class="btn sm primary" data-act="member-save" type="button"${changed ? '' : ' disabled'}>${esc(t('save'))}</button>` +
      (lead ? '' : `<hr>${toggle('memberActive', t('takesPart'), m.active)}`) +
      `<div class="menu">${canGive ? `<button data-act="member-lead" type="button">${esc(t(isTeam() ? 'makeLead' : 'giveWork'))}</button>` : ''}` +
      (d.participants.length > 1 ? `<button class="danger" data-act="member-remove" type="button">${IC.trash} ${esc(t('removeMember'))}</button>` : '') +
      '</div>'
    );
  },

  'add-agent'(p) {
    const d = S.detail;
    const inside = d.isRoom ? d.participants.map((x) => x.agent) : [d.agent];
    const free = shownAgents().filter((a) => a.available && !inside.includes(a.id));
    if (!free.length) return `<p>${esc(t('noneToAdd'))}</p>`;
    if (!p.draft) p.draft = { agent: free[0].id, model: '', effort: '' };
    modelsForPanel(p, p.draft.agent);
    return (
      `<h2>${esc(t('addAgent'))}</h2>${d.isRoom ? '' : `<p>${esc(t('addMakesRoom'))}</p>`}${agentSelect(free, p.draft.agent)}${modelPickers(p.draft, 'draft')}` +
      `<button class="btn sm primary" data-act="confirm-add" type="button">${esc(t('add'))}</button>`
    );
  },

  auto(p) {
    const d = S.detail;
    if (!d || d.isRoom) return '';
    const rule = autoRule();
    if (d.directCodex) {
      if (!p.draft) {
        p.draft = {
          mode: 'wait',
          agent: '',
          model: '',
          effort: '',
          prompt: (rule && rule.prompt) || '',
          rounds: (rule && rule.maxRounds) || 3,
          awake: !rule || rule.keepAwake !== false,
        };
      }
      const f = p.draft;
      return (
        `<h2>${esc(t('autoTitle'))}</h2><p>${esc(t('autoHintDirectCodex'))}</p>` +
        `<input class="input any" data-draft-text="prompt" data-focus="ac-prompt" placeholder="${esc(t('autoPrompt'))}" aria-label="${esc(t('autoPrompt'))}" value="${esc(f.prompt)}">` +
        `<div><label class="pop-line"><span>${esc(t('autoRounds'))}</span><select class="sel" style="width:70px" data-draft-num="rounds" data-focus="ac-rounds">${[1, 2, 3, 5, 8].map((n) => option(n, n, n === f.rounds)).join('')}</select></label>` +
        `${toggle('awake', t('autoAwake'), f.awake)}</div><p>${esc(t('autoNeedsOpenDirect'))}</p>` +
        `<div class="row"><button class="btn sm primary" data-act="auto-save" type="button">${esc(t(rule ? 'save' : 'turnOn'))}</button>${rule ? `<button class="btn sm danger" data-act="clear-auto" type="button">${esc(t('turnOff'))}</button>` : ''}</div>`
      );
    }
    const known0 = autoRule() && autoRule().backupAgent;
    const others = shownAgents(known0).filter((a) => a.available && a.id !== d.agent);
    if (!p.draft) {
      const known = rule && others.some((a) => a.id === rule.backupAgent);
      p.draft = {
        mode: (rule && rule.mode) || (others.length ? 'smart' : 'wait'),
        agent: known ? rule.backupAgent : (others[0] || {}).id || '',
        model: (known && rule.backupModel) || '',
        effort: (known && rule.backupEffort) || '',
        prompt: (rule && rule.prompt) || '',
        rounds: (rule && rule.maxRounds) || 3,
        awake: !rule || rule.keepAwake !== false,
      };
    }
    const f = p.draft;
    const backup = f.mode !== 'wait' && others.length;
    if (backup) modelsForPanel(p, f.agent);
    return (
      `<h2>${esc(t('autoTitle'))}</h2>${tabs('mode', others.length ? ['smart', 'wait', 'handoff'] : ['wait'], f.mode, (m) => t('auto_' + m))}<p>${esc(t('autoHint_' + f.mode))}</p>` +
      (backup ? `<h3>${esc(t('autoBackup'))}</h3>${agentSelect(others, f.agent)}${modelPickers(f, 'draft')}` : '') +
      `<input class="input any" data-draft-text="prompt" data-focus="ac-prompt" placeholder="${esc(t('autoPrompt'))}" aria-label="${esc(t('autoPrompt'))}" value="${esc(f.prompt)}">` +
      `<div><label class="pop-line"><span>${esc(t('autoRounds'))}</span><select class="sel" style="width:70px" data-draft-num="rounds" data-focus="ac-rounds">${[1, 2, 3, 5, 8].map((n) => option(n, n, n === f.rounds)).join('')}</select></label>` +
      `${toggle('awake', t('autoAwake'), f.awake)}</div><p>${esc(t('autoNeedsOpen'))}</p>` +
      `<div class="row"><button class="btn sm primary" data-act="auto-save" type="button">${esc(t(rule ? 'save' : 'turnOn'))}</button>${rule ? `<button class="btn sm danger" data-act="clear-auto" type="button">${esc(t('turnOff'))}</button>` : ''}</div>`
    );
  },
};

/* ---------- What the panels' controls do ---------- */
const memberUpdate = (action, agent, fields) =>
  invoke('update_room_participant', Object.assign({ roomId: S.currentId, action, agent, model: null, effort: null, active: null, role: null }, fields));

async function panelRoomChange(run) {
  await attempt(run);
  await reloadDetail();
  renderPopover();
}

async function setProvider(id, show) {
  const hidden = new Set((S.prefs && S.prefs.hiddenProviders) || []);
  const pinned = new Set((S.prefs && S.prefs.pinnedProviders) || []);
  // Pinning one provider hides every other that is not pinned: pin what is on screen now, too
  if (show) S.state.limits.providers.filter((x) => x.visible).forEach((x) => pinned.add(x.id));
  hidden[show ? 'delete' : 'add'](id);
  pinned[show ? 'add' : 'delete'](id);
  await savePrefs({ hiddenProviders: [...hidden], pinnedProviders: [...pinned] });
  await refreshState(false);
}

async function panelChange(el) {
  const p = S.popover;
  if (!p) return;
  const d = el.dataset;
  if ('draftAgent' in d) {
    Object.assign(p.draft, { agent: el.value, model: '', effort: '' });
  } else if (d.draftNum) {
    p.draft[d.draftNum] = Number(el.value);
    return;
  } else if (d.deputy) {
    const list = p.draft.deputies.filter((id) => id !== d.deputy);
    p.draft.deputies = el.checked ? list.concat(d.deputy) : list;
    return saveChain(p);
  } else if (d.toggle === 'provider') {
    await setProvider(d.arg, el.checked);
  } else if (d.toggle === 'agentShown') {
    const hidden = new Set((S.prefs && S.prefs.hiddenAgents) || []);
    hidden[el.checked ? 'delete' : 'add'](d.arg);
    await savePrefs({ hiddenAgents: [...hidden] });
    renderHome();
    if (S.mode === 'chat') renderTools();
  } else if (d.toggle === 'keepInTray' || d.toggle === 'notifications') {
    return savePrefs({ [d.toggle]: el.checked });
  } else if (d.toggle === 'mobileRemote') {
    const st = await attempt(() => invoke('mobile_set_enabled', { enabled: el.checked }));
    if (st) {
      S.mobile = st.enabled && !st.offer ? (await invoke('mobile_create_offer').catch(() => st)) : st;
      renderFoot();
      renderPopover();
    }
    return;
  } else if (d.toggle === 'awake') {
    p.draft.awake = el.checked;
    return;
  } else if (d.toggle === 'autoExecute') {
    return panelRoomChange(() => invoke('set_room_mode', { roomId: S.currentId, mode: null, autoExecute: el.checked }));
  } else if (d.toggle === 'chain') {
    p.draft.chainEnabled = el.checked;
    if (el.checked && !p.draft.deputies.length) p.draft.deputies = S.detail.participants.filter((x) => x.role !== 'lead').map((x) => x.agent);
    return saveChain(p);
  } else if (d.toggle === 'memberActive') {
    return panelRoomChange(() => memberUpdate('update', p.arg, { active: el.checked }));
  }
  renderPopover();
}

function saveChain(p) {
  renderPopover();
  return panelRoomChange(() => invoke('set_room_chain', { roomId: S.currentId, enabled: p.draft.chainEnabled, deputies: p.draft.deputies }));
}

const WS_AGENT_SOURCES = ['orca', 'codex', 'claude', 'opencode', 'antigravity'];

function wsSourceMode() {
  return (S.workspaces && S.workspaces.sourceMode) || (S.prefs && S.prefs.workspaceSourceMode) || 'all';
}

function wsSourceAgents() {
  const list = (S.workspaces && S.workspaces.sourceAgents) || (S.prefs && S.prefs.workspaceSourceAgents) || [];
  return Array.isArray(list) ? list : [];
}

function wsSourceIcon(id) {
  const label = t('wsSourceName_' + id);
  if (id === 'orca') {
    return `<span class="ws-src-ic" data-agent="other" title="${esc(label)}"><img src="icons/orca-mark.png" alt="" draggable="false"></span>`;
  }
  const logo = AGENT_LOGOS[id];
  if (logo) {
    return `<span class="ws-src-ic" data-agent="${esc(id)}" title="${esc(label)}"><img src="icons/agents/${logo}" alt="" draggable="false"></span>`;
  }
  return '';
}

function wsPathNorm(p) {
  return String(p || '').trim().replace(/\//g, '\\').replace(/\\+$/, '').toLowerCase();
}

function looksLikeFolderPath(q) {
  const s = String(q || '').trim();
  return /^([a-zA-Z]:[\\/]|\\\\|~($|[\\/]))/.test(s);
}

function filteredWorkspaces(query) {
  const ws = S.workspaces;
  const items = (ws && Array.isArray(ws.items) ? ws.items : []).slice();
  const mode = wsSourceMode();
  const pickedAgents = wsSourceAgents();
  const activeSources = mode === 'app'
    ? ['app']
    : mode === 'agents'
      ? (pickedAgents.length ? pickedAgents : WS_AGENT_SOURCES)
      : ['app', ...WS_AGENT_SOURCES];
  const activeSet = new Set(activeSources);
  const q = String(query || '').trim().toLowerCase();

  const matching = items.filter((it) => {
    const srcs = Array.isArray(it.sources) ? it.sources : [];
    if (!srcs.some((s) => activeSet.has(s))) return false;
    if (!q) return true;
    return (
      String(it.name || '').toLowerCase().includes(q) ||
      String(it.parent || '').toLowerCase().includes(q) ||
      String(it.path || '').toLowerCase().includes(q)
    );
  });

  const scoreOf = (it) => {
    const st = it.sourceTimes || {};
    let best = 0;
    for (const s of activeSources) {
      const v = Number(st[s] || 0);
      if (v > best) best = v;
    }
    return best || Number(it.lastUsedAt || 0);
  };

  matching.sort((a, b) => {
    if (mode === 'app') {
      const ra = a.appRank != null ? a.appRank : 999999;
      const rb = b.appRank != null ? b.appRank : 999999;
      if (ra !== rb) return ra - rb;
    }
    const diff = scoreOf(b) - scoreOf(a);
    if (diff !== 0) return diff;
    return String(a.name || '').localeCompare(String(b.name || ''));
  });
  return matching;
}

function folderControlsHtml() {
  const mode = wsSourceMode();
  const pickedAgents = wsSourceAgents();
  const counts = {};
  for (const s of (S.workspaces && S.workspaces.sources) || []) counts[s.id] = s.count || 0;
  const modeBtns = ['all', 'app', 'agents']
    .map((m) => `<button data-ws-mode="${m}" data-focus="ws-mode-${m}" aria-pressed="${m === mode}" type="button">${esc(t('wsSource_' + m))}</button>`)
    .join('');
  let chips = '';
  if (mode === 'agents') {
    const orderedAgents = ['orca', ...inOrder(['codex', 'claude', 'opencode', 'antigravity'], (id) => id)];
    const shown = orderedAgents.filter((id) => (counts[id] || 0) > 0 || pickedAgents.includes(id));
    const allOn = pickedAgents.length === 0;
    chips =
      `<div class="folder-chips" role="group">` +
      `<button class="ws-chip" data-ws-agent="__all__" aria-pressed="${allOn}" type="button">${esc(t('wsAllAgents'))}</button>` +
      shown
        .map((id) => {
          const on = !allOn && pickedAgents.includes(id);
          const n = counts[id] || 0;
          return (
            `<button class="ws-chip" data-agent="${esc(id === 'orca' ? 'other' : id)}" data-ws-agent="${esc(id)}" aria-pressed="${on}" type="button">` +
            `${wsSourceIcon(id)}<span>${esc(t('wsSourceName_' + id))}</span>${n ? `<small>${n}</small>` : ''}</button>`
          );
        })
        .join('') +
      `</div>`;
  }
  return `<div class="tabs folder-tabs" role="group">${modeBtns}</div>${chips}`;
}

function folderBodyHtml(p) {
  if (p.draft && p.draft.loading && !S.workspaces) {
    return `<div class="folder-empty"><span class="spin s"></span><span>${esc(t('loading'))}</span></div>`;
  }
  const q = (p.draft && p.draft.query) || '';
  const mode = wsSourceMode();
  const pickedAgents = wsSourceAgents();
  const showBadges = mode === 'all' || (mode === 'agents' && pickedAgents.length !== 1);
  const curNorm = wsPathNorm(S.workspace);
  const list = filteredWorkspaces(q);
  const hidden = (S.workspaces && Array.isArray(S.workspaces.hidden) ? S.workspaces.hidden : []);

  let html = '';
  if (looksLikeFolderPath(q)) {
    const cleanQ = q.trim();
    html +=
      `<button class="folder-use-path" data-act="use-typed-folder" type="button">` +
      `${IC.folderOpen}<span class="grow" dir="ltr">${esc(cleanQ)}</span><small>${esc(t('folderUsePath'))}</small></button>`;
  }

  if (list.length) {
    html +=
      `<div class="folder-list">` +
      list
        .map((it) => {
          const isCur = curNorm && wsPathNorm(it.path) === curNorm;
          const agentBadges = showBadges
            ? (it.sources || []).filter((s) => s !== 'app').slice(0, 4).map(wsSourceIcon).join('')
            : '';
          return (
            `<div class="folder-row${isCur ? ' is-current' : ''}">` +
            `<button class="folder-pick" data-folder="${esc(it.path)}" title="${esc(it.path)}" type="button">` +
            `<span class="folder-ic">${isCur ? IC.check : IC.folder}</span>` +
            `<span class="folder-meta"><b dir="ltr">${esc(it.name || folderName(it.path))}</b>` +
            (it.parent ? `<small dir="ltr">${esc(it.parent)}</small>` : '') +
            `</span>` +
            (agentBadges ? `<span class="folder-srcs">${agentBadges}</span>` : '') +
            `</button>` +
            `<button class="icon-btn folder-hide" data-hide-folder="${esc(it.path)}" title="${esc(t('wsHideHint'))}" aria-label="${esc(t('wsHideHint'))}" type="button">${IC.eyeOff}</button>` +
            `</div>`
          );
        })
        .join('') +
      `</div>`;
  } else if (!looksLikeFolderPath(q)) {
    html += `<div class="folder-empty">${esc(t(q.trim() ? 'wsNoMatches' : 'wsEmpty'))}</div>`;
  }

  if (hidden.length) {
    const open = !!(p.draft && p.draft.showHidden);
    html +=
      `<div class="folder-hidden-wrap"><div class="folder-hidden-bar">` +
      `<button class="btn sm quiet" data-act="toggle-hidden-folders" type="button">${IC.eyeOff} ${esc(t('wsHiddenCount', hidden.length))}</button>` +
      `<button class="btn sm quiet" data-act="restore-all-folders" type="button">${esc(t('wsRestoreAll'))}</button>` +
      `</div>` +
      (open
        ? `<div class="folder-hidden-list">` +
          hidden
            .map(
              (h) =>
                `<div class="folder-hidden-row"><span class="folder-meta"><b dir="ltr">${esc(h.name || folderName(h.path))}</b>` +
                (h.parent ? `<small dir="ltr">${esc(h.parent)}</small>` : '') +
                `</span><button class="icon-btn" data-unhide-folder="${esc(h.path)}" title="${esc(t('wsRestore'))}" aria-label="${esc(t('wsRestore'))}" type="button">${IC.eye}</button></div>`
            )
            .join('') +
          `</div>`
        : '') +
      `</div>`;
  }
  return html;
}

function renderFolderControls(p) {
  const host = $('#folderControls');
  if (host) paint(host, folderControlsHtml(p));
}

function renderFolderBody(p) {
  const host = $('#folderBody');
  if (host) paint(host, folderBodyHtml(p));
}

async function applyWorkspaceSources(mode, agents) {
  if (S.workspaces) {
    S.workspaces.sourceMode = mode;
    S.workspaces.sourceAgents = agents;
  }
  if (S.prefs) {
    S.prefs.workspaceSourceMode = mode;
    S.prefs.workspaceSourceAgents = agents;
  }
  if (S.popover && S.popover.kind === 'folder') {
    renderFolderControls(S.popover);
    renderFolderBody(S.popover);
    positionPopover(S.popover);
  }
  const res = await attempt(() => invoke('set_workspace_sources', { mode, agents }));
  if (res && typeof res === 'object') {
    S.workspaces = res;
    if (S.popover && S.popover.kind === 'folder') {
      renderFolderControls(S.popover);
      renderFolderBody(S.popover);
      positionPopover(S.popover);
    }
  }
}

async function hideWorkspacePath(path) {
  if (!path) return;
  const res = await attempt(() => invoke('hide_workspace', { path }));
  if (res && typeof res === 'object') {
    S.workspaces = res;
    toast(t('wsHiddenToast'));
    if (S.popover && S.popover.kind === 'folder') {
      renderFolderControls(S.popover);
      renderFolderBody(S.popover);
      positionPopover(S.popover);
    }
  }
}

async function unhideWorkspacePath(path) {
  if (!path) return;
  const res = await attempt(() => invoke('unhide_workspace', { path }));
  if (res && typeof res === 'object') {
    S.workspaces = res;
    if (!res.hidden || !res.hidden.length) {
      if (S.popover && S.popover.draft) S.popover.draft.showHidden = false;
    }
    toast(t('wsRestoredToast'));
    if (S.popover && S.popover.kind === 'folder') {
      renderFolderControls(S.popover);
      renderFolderBody(S.popover);
      positionPopover(S.popover);
    }
  }
}

const PANEL_ACTIONS = {
  'toggle-hidden-folders': () => {
    if (!S.popover || S.popover.kind !== 'folder') return;
    S.popover.draft.showHidden = !S.popover.draft.showHidden;
    renderFolderBody(S.popover);
    positionPopover(S.popover);
  },
  'restore-all-folders': async (el) => {
    const res = await attempt(() => invoke('clear_hidden_workspaces'), el);
    if (res && typeof res === 'object') {
      S.workspaces = res;
      if (S.popover && S.popover.draft) S.popover.draft.showHidden = false;
      toast(t('wsRestoredToast'));
      if (S.popover && S.popover.kind === 'folder') {
        renderFolderControls(S.popover);
        renderFolderBody(S.popover);
        positionPopover(S.popover);
      }
    }
  },
  'use-typed-folder': () => {
    if (!S.popover || S.popover.kind !== 'folder') return;
    const raw = String((S.popover.draft && S.popover.draft.query) || '').trim();
    if (!raw) return;
    S.workspace = raw;
    closePopover();
    renderHome();
  },
  'hide-provider': (el) => {
    closePopover();
    setProvider(el.dataset.arg, false);
  },
  'mobile-new-code': async (el) => {
    const st = await attempt(() => invoke('mobile_create_offer'), el);
    if (st) {
      S.mobile = st;
      renderPopover();
    }
  },
  'mobile-revoke': async (el) => {
    if (!(await attempt(() => invoke('mobile_revoke_device', { deviceId: el.dataset.arg }), el))) return;
    S.mobile = await invoke('mobile_status').catch(() => S.mobile);
    renderPopover();
    toast(t('mobileRevoked'));
  },
  'mobile-open-ts': async (el) => {
    await attempt(() => invoke('mobile_open_tailscale'), el);
  },
  'member-save': (el) => {
    const { arg, draft } = S.popover;
    attempt(() => memberUpdate('update', arg, { model: draft.model, effort: draft.effort }), el).then((ok) => ok && (closePopover(), toast(t('saved')), reloadDetail()));
  },
  'member-lead': (el) => {
    const { arg } = S.popover;
    attempt(() => memberUpdate('set_lead', arg, { active: true, role: 'lead' }), el).then((ok) => ok && (closePopover(), reloadDetail()));
  },
  'member-remove': async (el) => {
    const { arg } = S.popover;
    const m = S.detail.participants.find((x) => x.agent === arg);
    closePopover();
    if (m && m.working && !(await confirmDialog({ title: t('removeBusyTitle', m.name), body: t('removeBusyBody'), action: t('removeMember'), danger: true }))) return;
    if (await attempt(() => memberUpdate('remove', arg), el)) reloadDetail();
  },
  'confirm-add': async (el) => {
    const f = S.popover.draft;
    const args = { agent: f.agent, model: f.model || null, effort: f.effort || null };
    const id = S.currentId;
    if (S.detail.isRoom) {
      if (await attempt(() => memberUpdate('add', f.agent, { model: args.model, effort: args.effort, active: true, role: 'advisor' }), el)) {
        closePopover();
        reloadDetail();
      }
      return;
    }
    const res = await attempt(() => invoke('promote_to_room', Object.assign({ orcaId: id }, args)), el);
    if (!res) return;
    if (S.drafts[id]) {
      saveDraft(res.id, S.drafts[id]);
      saveDraft(id, '');
    }
    refreshSessions(false);
    if (S.currentId === id) openChat(res.id);
  },
  'auto-save': async (el) => {
    const f = S.popover.draft;
    const backup = f.mode !== 'wait';
    if (f.mode === 'handoff' && !f.agent) return toast(t('autoNeedBackup'), true);
    const input = {
      id: S.currentId,
      enabled: true,
      mode: f.mode,
      backupAgent: (backup && f.agent) || null,
      backupModel: (backup && f.model) || null,
      backupEffort: (backup && f.effort) || null,
      prompt: f.prompt,
      keepAwake: f.awake,
      maxRounds: f.rounds,
    };
    if (!(await attempt(() => invoke('save_auto_continue', { input }), el))) return;
    closePopover();
    toast(t('autoSaved'));
    refreshState(false);
    reloadDetail();
  },
};
