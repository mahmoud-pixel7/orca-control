'use strict';

/* Reading data on a timer, reacting to clicks, and starting up. */

let stateJob = null;
async function refreshState(force) {
  if (stateJob) {
    await stateJob;
    if (!force) return;
  }
  stateJob = invoke('get_app_state', { force: !!force })
    .then((st) => {
      const wasUp = orcaUp();
      S.state = st;
      // Lists that failed while Orca was closed can be read now
      if (!wasUp && orcaUp()) for (const id in S.models) if (S.models[id].error) S.modelsAt[id] = 0;
      if (!S.prefs && st.prefs) {
        S.prefs = st.prefs;
        S.theme = st.prefs.theme || 'dark';
        S.lang = st.prefs.lang || 'ar';
      } else if (st.prefs) {
        S.prefs.recentWorkspaces = st.prefs.recentWorkspaces;
        S.prefs.hiddenWorkspaces = st.prefs.hiddenWorkspaces || [];
        S.prefs.workspaceSourceMode = st.prefs.workspaceSourceMode || 'all';
        S.prefs.workspaceSourceAgents = st.prefs.workspaceSourceAgents || [];
        S.prefs.pinnedSessions = st.prefs.pinnedSessions || [];
      }
      renderShell();
      if (S.popover?.kind === 'limit' && S.popover.arg === 'claude') renderPopover();
      renderHome();
      if (S.mode === 'chat') {
        renderStatus();
        renderTools();
        syncSend();
      }
    })
    .catch(() => {})
    .finally(() => (stateJob = null));
  await stateJob;
}

let sessionsJob = null;
function refreshSessions(force) {
  if (!sessionsJob) {
    sessionsJob = invoke('get_sessions', { force: !!force })
      .then((res) => {
        const items = res.items || [];
        noteFinished(S.sessions, items);
        S.sessions = items;
      })
      .catch(() => {
        S.sessions = S.sessions || [];
      })
      .finally(() => {
        sessionsJob = null;
        renderSidebar();
      });
  }
  return sessionsJob;
}

/* ---------- Orca itself ---------- */
async function engineCommand({ run, until, done }) {
  if (S.engineBusy) return;
  S.engineBusy = true;
  closePopover();
  const redraw = () => (S.mode === 'new' ? renderHome() : renderStatus());
  redraw();
  const ok = await attempt(run);
  if (ok && until) {
    const end = Date.now() + 25e3;
    do {
      await sleep(900);
      await refreshState(true);
    } while (!until((S.state && S.state.orca) || {}) && Date.now() < end);
  }
  await refreshState(true);
  S.engineBusy = false;
  redraw();
  if (ok) {
    const reached = !until || until((S.state && S.state.orca) || {});
    toast(t(reached ? done : 'errOrcaTimeout'), !reached);
  }
  refreshSessions(true);
  if (S.mode === 'chat') reloadDetail();
}

/** Asks first when the action would cut off agents that are working. */
async function engineAction(name) {
  const running = orcaUp();
  const busy = running ? busyChats() : 0;
  const restart = name.startsWith('start-') || name === 'apply-lowram';
  if (busy && (restart || name === 'stop-orca')) {
    const ok = await confirmDialog({ title: t('busyTitle', busy), body: t('busyBody'), action: t(name === 'stop-orca' ? 'stopOrca' : 'restartAnyway'), danger: true });
    if (!ok) return;
  }
  const up = (o) => o.running && o.reachable !== false;
  if (name.startsWith('start-')) {
    const mode = name.slice(6);
    await engineCommand({ run: () => invoke('start_orca', { mode }), until: up, done: 'orcaStarted' });
    savePrefs({ orcaPreferredMode: mode });
  } else if (name === 'stop-orca') {
    await engineCommand({ run: () => invoke('stop_orca'), done: 'orcaStopped' });
  } else {
    await engineCommand({
      run: () => invoke('repair_and_optimize_orca', { repairPaths: name === 'repair-paths', applyLowRam: name === 'apply-lowram' }),
      until: running ? up : null,
      done: 'repairedOk',
    });
    S.models = {};
    if (S.mode === 'new') renderHome();
    else renderTools();
  }
}

/* ---------- Named buttons ---------- */
const ACTIONS = {
  'toggle-theme': () => {
    S.theme = S.theme === 'dark' ? 'light' : 'dark';
    renderChrome();
    syncVisualThemes(S.theme);
    savePrefs({ theme: S.theme });
  },
  'toggle-lang': () => {
    S.lang = S.lang === 'ar' ? 'en' : 'ar';
    savePrefs({ lang: S.lang });
    renderShell();
    if (S.mode === 'new') return showHome();
    const id = S.currentId;
    S.currentId = null;
    openChat(id);
  },
  'new-chat': () => showHome(true),
  'more-rows': () => {
    S.listLimit = (S.listLimit || 150) + 200;
    renderSidebar();
  },
  'refresh-limits': async () => {
    if (S.spin.limits) return;
    S.spin.limits = true;
    $('#limits')._busy = true;
    renderLimits();
    await Promise.all([refreshState(true), sleep(450)]);
    S.spin.limits = false;
    $('#limits')._busy = false;
    renderLimits();
  },
  'refresh-sidebar': async () => {
    if (S.spin.side) return;
    S.spin.side = true;
    renderChrome();
    await Promise.all([refreshSessions(true), refreshState(true), sleep(450)]);
    S.spin.side = false;
    renderChrome();
  },
  'refresh-chat': async () => {
    if (S.spin.chat || S.mode !== 'chat') return;
    S.spin.chat = true;
    renderHead();
    await Promise.all([reloadDetail(), refreshSessions(false), sleep(450)]);
    S.spin.chat = false;
    renderHead();
  },
  'refresh-all': async () => {
    closePopover();
    S.models = {};
    S.spin.side = true;
    S.spin.limits = true;
    renderChrome();
    renderLimits();
    await Promise.all([refreshState(true), refreshSessions(true), sleep(450)]);
    if (S.mode === 'chat') await reloadDetail();
    S.spin.side = false;
    S.spin.limits = false;
    renderChrome();
    renderLimits();
    toast(t('refreshed'));
  },
  'attach-pick': pickAttachmentsDialog,
  'clear-quote': () => {
    delete S.quotes[chatKey()];
    renderQuoteBar();
    syncSend();
  },
  'quote-selection': quoteCurrentSelection,
  'toggle-search': () => toggleChatSearch(),
  'close-search': () => toggleChatSearch(false),
  'find-prev': () => stepChatSearch(-1),
  'find-next': () => stepChatSearch(1),
  'toggle-files': toggleFilesDrawer,
  'close-files': () => {
    S.filesDrawer.open = false;
    renderHead();
    renderFilesDrawer();
  },
  'refresh-files': loadSessionFiles,
  'open-workspace-folder': () => {
    const ws = (S.filesDrawer.data && S.filesDrawer.data.workspacePath) || (S.detail && S.detail.workspacePath);
    if (ws) attempt(() => invoke('open_path_in_explorer', { path: ws }));
  },
  'test-notification': async (el) => {
    const res = await attempt(() => invoke('test_notification'), el);
    if (!res) return;
    if (!res.ok) return toast(t('testNotifFailed'), true);
    const warn = {
      app_off: 'testNotifAppOff',
      win_off: 'testNotifWinOff',
      win_app_off: 'testNotifWinAppOff',
      win_dnd: 'testNotifDnd',
    }[res.warning];
    toast(t(warn || 'testNotifSent'), !!warn);
  },
  'retry-models': async (el) => {
    const id = el.dataset.agentId;
    el.disabled = true;
    const res = await ensureModels(id, true);
    if (!modelList(id).length && !(res && res.fixedModel)) toast(t('modelsFailedWhy', agentName(id), friendlyError((res && res.error) || '')), true);
    if (el.isConnected) el.disabled = false;
    renderHome();
    if (S.mode === 'chat') renderTools();
    renderPopover();
  },
  'browse-folder': async (el) => {
    const picked = await attempt(() => invoke('pick_folder', { initial: S.workspace || null }), el);
    if (typeof picked !== 'string') return;
    S.workspace = picked;
    invoke('get_workspaces', { force: true }).then((w) => (S.workspaces = w)).catch(() => {});
    closePopover();
    renderHome();
  },
  send: sendNow,
  mention: openMentions,
  stop: stopChat,
  jump: () => {
    const box = $('#messages');
    box.scrollTo({ top: box.scrollHeight, behavior: 'smooth' });
  },
  rename: () => {
    closePopover();
    renameChat();
  },
  reveal: async (el) => {
    if (S.state && S.state.orca && S.state.orca.mode === 'headless') return toast(t('headlessNote'));
    if (await attempt(() => invoke('reveal_in_orca', { id: S.currentId }), el)) closePopover();
  },
  'delete-room': async () => {
    const id = S.currentId;
    const name = (S.detail && S.detail.title) || '';
    closePopover();
    if (!(await confirmDialog({ title: t('deleteRoomTitle', name), body: t(isWorking() ? 'deleteRoomBusy' : 'deleteRoomBody'), action: t('deleteRoom'), danger: true }))) return;
    if (!(await attempt(() => invoke('delete_room', { roomId: id })))) return;
    saveDraft(id, '');
    seenDetails.delete(id);
    S.sessions = (S.sessions || []).filter((x) => x.id !== id);
    if (S.currentId === id) showHome();
    refreshSessions(true);
  },
  'room-discuss': (el) => roomCommand('room_discuss_round', el),
  'room-execute': (el) => roomCommand('room_execute_lead', el),
  'room-review': (el) => roomCommand('room_review', el),
  'do-ideas': doIdeas,
  'cancel-handoff': () => {
    S.sel.touched = false;
    renderTools();
    renderStatus();
  },
  'clear-auto': async (el) => {
    if (!(await attempt(() => invoke('clear_auto_continue', { id: S.currentId }), el))) return;
    closePopover();
    toast(t('autoStopped'));
    if (S.detail) S.detail.autoContinue = null;
    await refreshState(false);
    reloadDetail();
  },
  'reuse-last': () => {
    const last = (S.detail.items || []).filter((x) => x.role === 'user').pop();
    if (last) putInBox(S.currentId, last.text);
  },
  'continue-archive': () => {
    closePopover();
    const d = S.detail;
    if (d.workspacePath) S.workspace = d.workspacePath;
    const a = installedAgents().find((x) => x.available && agentKey(x.id) === agentKey(d.agent));
    if (a) S.picked = [{ agent: a.id, model: '', effort: '', role: 'lead' }];
    if (d.handoffPrompt) saveDraft('new', d.handoffPrompt);
    showHome(true);
  },
  'retry-chat': () => {
    paint($('#msgs'), '<div class="blank"><span class="spin"></span></div>');
    refreshDetail(true);
  },
  mic: toggleMic,
  'mic-cancel': cancelMic,
};
for (const name of ['start-headless', 'start-desktop', 'stop-orca', 'repair-paths', 'apply-lowram']) ACTIONS[name] = () => engineAction(name);
Object.assign(ACTIONS, PANEL_ACTIONS);

/* ---------- Clicks ---------- */
function copyText(text, el) {
  navigator.clipboard.writeText(text).then(
    () => {
      toast(t('copied'));
      el.blur();
    },
    () => toast(t('copyFailed'), true)
  );
}

async function togglePin(id) {
  if (!id) return;
  const row = (S.sessions || []).find((x) => x.id === id);
  const current = row ? isSessionPinned(row) : ((S.prefs && S.prefs.pinnedSessions) || []).includes(id);
  const next = !current;
  if (row) row.pinned = next;
  if (S.prefs) {
    const list = (S.prefs.pinnedSessions || []).filter((x) => x !== id);
    if (next) list.unshift(id);
    S.prefs.pinnedSessions = list;
  }
  renderSidebar();
  if (S.mode === 'chat' && S.currentId === id) renderHead();
  const res = await attempt(() => invoke('set_session_pinned', { id, pinned: next }));
  if (res && Array.isArray(res.pinnedSessions) && S.prefs) {
    S.prefs.pinnedSessions = res.pinnedSessions;
  }
  refreshSessions(false);
}

function pickAgent(id) {
  const at = S.picked.findIndex((p) => p.agent === id);
  if (at < 0) S.picked.push({ agent: id, model: '', effort: '', role: 'advisor' });
  else if (S.picked.length > 1) S.picked.splice(at, 1);
  renderHome();
}

document.addEventListener('toggle', (e) => {
  const det = e.target;
  if (det && det.classList && det.classList.contains('act-group')) {
    const id = det.dataset.actId;
    if (id) {
      if (det.open) openActivities.add(id);
      else openActivities.delete(id);
    }
  }
}, true);

document.addEventListener('click', async (e) => {
  const imgHit = e.target.closest('img.chat-img');
  if (imgHit && imgHit.src) {
    e.preventDefault();
    e.stopPropagation();
    return openImageLightbox(imgHit);
  }
  const el = e.target.closest('button, a, #popBack');
  if (!el) return;
  const d = el.dataset;
  if (el.id === 'popBack') return closePopover();
  if ('visualExpand' in d) return openVisualModal(el.closest('.visual-box'));
  if ('visualBrowser' in d) {
    const box = el.closest('.visual-box');
    if (!box) return;
    return attempt(() =>
      invoke('open_visual_in_browser', {
        kind: box.dataset.visualKind || 'orca',
        sessionId: box.dataset.sessionId || (S.detail && S.detail.sessionId) || null,
        file: box.dataset.visualFile || null,
        src: box.dataset.visualSrc || null,
      })
    );
  }
  if (el.tagName === 'A') {
    e.preventDefault();
    return attempt(() => invoke('open_link', { url: el.href }));
  }
  if ('copy' in d) return copyText($('code', el.closest('.code')).textContent, el);
  if ('copyMsg' in d) {
    const node = el.closest('.said');
    const bodies = $$('.md.msg-body', node);
    const targets = bodies.length ? bodies : $$('.md', node);
    return copyText(targets.map((x) => x.innerText).join('\n\n'), el);
  }
  if ('quoteMsg' in d) {
    const node = el.closest('.said');
    const bodies = $$('.md.msg-body', node);
    const targets = bodies.length ? bodies : $$('.md', node);
    const txt = targets.map((x) => x.innerText).join('\n').trim();
    return setQuoteForCurrent(txt, d.author || '');
  }
  if (d.branchMsg != null) return branchFromMessage(Number(d.branchMsg));
  if (d.jumpMsg != null) return jumpToMessageIndex(Number(d.jumpMsg));
  if (d.removeAtt != null) {
    const key = chatKey();
    const list = S.attachments[key];
    if (Array.isArray(list)) {
      list.splice(Number(d.removeAtt), 1);
      renderAttachments();
      syncSend();
    }
    return;
  }
  if (d.openLocalFile) {
    const host = el.closest('[data-session-id]');
    const sid = (host && host.dataset.sessionId) || (S.detail && S.detail.sessionId) || null;
    const ws = (S.detail && S.detail.workspacePath) || null;
    return attempt(() => invoke('open_chat_file', { sessionId: sid, src: d.openLocalFile, workspacePath: ws, reveal: false }), el);
  }
  if (d.revealLocalFile) {
    const host = el.closest('[data-session-id]');
    const sid = d.sessionId || (host && host.dataset.sessionId) || (S.detail && S.detail.sessionId) || null;
    const ws = (S.detail && S.detail.workspacePath) || null;
    return attempt(() => invoke('open_chat_file', { sessionId: sid, src: d.revealLocalFile, workspacePath: ws, reveal: true }), el);
  }
  if (d.previewFile) return openFilePreviewModal(d.previewFile);
  if (d.revealFile) return attempt(() => invoke('open_path_in_explorer', { path: d.revealFile }));
  if (d.pop) return openPopover(el, d.pop, d.arg);
  if (d.pinId) return togglePin(d.pinId);
  if (d.openId) return openChat(d.openId);
  if (d.act) return ACTIONS[d.act](el);
  if (d.scope) {
    S.scope = d.scope;
    renderChrome();
    return renderSidebar();
  }
  if (d.pickAgent) return pickAgent(d.pickAgent);
  if (d.roomMode) {
    S.roomMode = d.roomMode;
    return renderHome();
  }
  if (d.lead) {
    S.picked.forEach((p) => (p.role = p.agent === d.lead ? 'lead' : 'advisor'));
    return renderHome();
  }
  if (d.folder) {
    S.workspace = d.folder;
    closePopover();
    return renderHome();
  }
  if (d.hideFolder) return hideWorkspacePath(d.hideFolder);
  if (d.unhideFolder) return unhideWorkspacePath(d.unhideFolder);
  if (d.wsMode) return applyWorkspaceSources(d.wsMode, wsSourceAgents());
  if (d.wsAgent) {
    if (d.wsAgent === '__all__') return applyWorkspaceSources('agents', []);
    const cur = wsSourceAgents();
    let next;
    if (!cur.length) {
      next = [d.wsAgent];
    } else if (cur.includes(d.wsAgent)) {
      next = cur.filter((x) => x !== d.wsAgent);
    } else {
      next = cur.concat(d.wsAgent);
    }
    return applyWorkspaceSources('agents', next);
  }
  if (d.draft) {
    const p = S.popover;
    if (p.kind !== 'room') {
      p.draft[d.draft] = d.value;
      return renderPopover();
    }
    const w = S.detail.workflow || {};
    if (isWorking() || w.waitingReset) return toast(t('errRoomBusy'), true);
    return panelRoomChange(() => invoke('set_room_mode', { roomId: S.currentId, mode: d.value, autoExecute: null }));
  }
  if (d.deputyUp) {
    const p = S.popover;
    const list = p.draft.deputies.filter((id) => S.detail.participants.some((x) => x.agent === id && x.role !== 'lead'));
    const i = Number(d.deputyUp);
    [list[i - 1], list[i]] = [list[i], list[i - 1]];
    p.draft.deputies = list;
    return saveChain(p);
  }
  if (d.unqueue) {
    if (await attempt(() => invoke('cancel_queued_message', { id: S.currentId, msgId: d.unqueue }), el)) reloadDetail();
    return;
  }
  if (d.sendQueued) {
    if (await attempt(() => invoke('send_queued_now', { id: S.currentId, msgId: d.sendQueued }), el)) reloadDetail();
    return;
  }
  if (d.approve) {
    $$('button', el.parentElement).forEach((b) => (b.disabled = true));
    const ok = await attempt(() => invoke('respond_approval', { sessionId: d.sid, itemId: d.item, revision: Number(d.rev), optionId: d.approve }));
    $$('button', el.parentElement).forEach((b) => (b.disabled = false));
    if (ok) afterAnswer();
    else reloadDetail();
  }
});

document.addEventListener('submit', (e) => {
  e.preventDefault();
  if ('answer' in e.target.dataset) sendAnswer(e.target);
});

document.addEventListener('dblclick', (e) => {
  if (e.target.id === 'chatTitle') renameChat();
});

document.addEventListener('change', (e) => {
  const el = e.target;
  const d = el.dataset;
  const field = d.modelFor ? 'model' : d.effortFor ? 'effort' : '';
  if (el.id === 'agentFilter') {
    S.agentFilter = el.value;
    renderSidebar();
  } else if (el.id === 'autoRun') {
    S.autoRun = el.checked;
  } else if (el.id === 'folderInput') {
    S.workspace = el.value.trim() || S.homePath;
    renderHome();
  } else if (el.id === 'chatAgent') {
    const now = S.detail;
    const same = el.value === now.agent;
    S.sel = { agent: el.value, model: same ? now.model || '' : '', effort: same ? now.effort || '' : '', touched: !same };
    renderTools();
    renderStatus();
  } else if (field) {
    const owner = d[field + 'For'];
    const sel = owner === 'home' ? S.picked.find((p) => p.agent === d.agentId) : owner === 'chat' ? S.sel : S.popover && S.popover.draft;
    if (!sel) return;
    sel[field] = el.value;
    if (field === 'model') sel.effort = '';
    if (owner === 'chat') sel.touched = true;
    if (owner === 'home') renderHome();
    else if (owner === 'chat') renderTools();
    else renderPopover();
  } else if (el.closest('#popover')) {
    panelChange(el);
  }
});

document.addEventListener('input', (e) => {
  if (e.target.id === 'searchInput') {
    S.query = e.target.value;
    renderSidebar();
  } else if (e.target.id === 'folderQuery') {
    if (S.popover && S.popover.kind === 'folder' && S.popover.draft) {
      S.popover.draft.query = e.target.value;
      renderFolderBody(S.popover);
      positionPopover(S.popover);
    }
  } else if (e.target.dataset.draftText) {
    S.popover.draft[e.target.dataset.draftText] = e.target.value;
  }
});

document.addEventListener('keydown', (e) => {
  const mod = e.ctrlKey || e.metaKey;
  if (e.key === 'Escape' && !e.defaultPrevented) {
    if (S.popover) closePopover();
    else if (S.chatSearch.open) toggleChatSearch(false);
    else if (S.hex.state === 'recording') cancelMic();
  } else if (e.key === 'Enter' && e.target.id === 'folderQuery') {
    e.preventDefault();
    const raw = e.target.value.trim();
    if (looksLikeFolderPath(raw)) {
      S.workspace = raw;
      closePopover();
      renderHome();
    } else {
      const first = filteredWorkspaces(raw)[0];
      if (first) {
        S.workspace = first.path;
        closePopover();
        renderHome();
      }
    }
  } else if (e.key === 'Enter' && e.target.id === 'folderInput') {
    e.target.blur();
    closePopover();
  } else if (mod && e.code === 'KeyF' && S.mode === 'chat') {
    e.preventDefault();
    toggleChatSearch(true);
  } else if (mod && e.code === 'KeyN') {
    e.preventDefault();
    showHome(true);
  } else if (mod && e.code === 'KeyK') {
    e.preventDefault();
    $('#searchInput').focus();
  }
});

window.addEventListener('resize', closePopover);
window.addEventListener('focus', () => {
  // OpenCode's list can change in its own window
  S.modelsAt.opencode = S.modelsAt.opencode2 = 0;
  refreshSessions(false);
  if (S.mode === 'chat') refreshDetail();
});

/* ---------- News from the backend ---------- */
function listen() {
  const on = (name, run) => window.__TAURI__.event.listen(name, (e) => run(e.payload || {}));
  on('hex-level', ({ rmsDb }) => {
    const btn = $('.mic.on');
    const level = Math.max(0, Math.min(1, (Number(rmsDb) + 55) / 45)) || 0;
    if (btn) btn.style.setProperty('--ring', `${(2 + level * 5).toFixed(1)}px`);
  });
  on('hex-lost', () => {
    if (S.hex.state !== 'recording') return;
    setMic('idle');
    toast(t('errHexLost'), true);
  });
  on('auto-continue-updated', () => {
    refreshState(false);
    refreshSessions(false);
    refreshDetail();
  });
  on('codex-direct-updated', ({ id }) => {
    refreshSessions(false);
    if (!id || id === S.currentId) refreshDetail();
  });
  on('orca-changed', async ({ ok, error }) => {
    await refreshState(true);
    refreshSessions(true);
    if (S.mode === 'chat') reloadDetail();
    if (!ok) toast(friendlyError(error), true);
  });
  on('confirm-close', async ({ working, waiting }) => {
    if ($('dialog.confirm')) return;
    const answer = await confirmDialog({
      title: working ? t('busyTitle', working) : t('closeWaitTitle', waiting),
      body: t(working ? 'busyBody' : 'closeWaitBody'),
      action: t('closeAnyway'),
      other: t('closeToTray'),
      danger: true,
    });
    if (answer) invoke('close_app', { keepRunning: answer === 'other' });
  });
  on('room-updated', ({ roomId }) => {
    refreshSessions(false);
    if (!roomId || roomId === S.currentId) refreshDetail();
  });
  on('agents-updated', ({ agents }) => {
    // An agent was updated and its path fixed: read its models again
    (agents || Object.keys(S.models)).forEach((id) => (S.modelsAt[id] = 0));
    refreshState(true);
    if (agents && agents.length) toast(t('agentsUpdated', joinNames(agents.map(agentName))));
  });
  on('mobile-changed', async () => {
    S.mobile = await invoke('mobile_status').catch(() => S.mobile);
    renderFoot();
    if (S.popover && S.popover.kind === 'mobile') renderPopover();
  });
  on('open-chat', ({ id }) => {
    if (id) openChat(id);
  });
}

window.addEventListener('focus', () => {
  if (S.mode !== 'chat' || !S.fresh.has(S.currentId)) return;
  sawChat(S.currentId);
  renderSidebar();
});

async function poll() {
  for (let tick = 1; ; tick++) {
    await sleep(1200);
    if (document.hidden) continue;
    if (S.mode === 'chat' && !(S.detail && !S.detail.live) && (isWorking() || S.detailMisses || tick % 4 === 0)) refreshDetail();
    if (tick % 5 === 0) refreshSessions(false);
    if (tick % 10 === 0 || (S.state && !orcaUp() && orcaStarting())) refreshState(false);
  }
}

setInterval(() => {
  for (const el of $$('[data-since]')) el.textContent = fmtElapsed(Date.now() - Number(el.dataset.since));
}, 1000);

async function boot() {
  listen();
  S.theme = Memo.get('theme', 'dark');
  S.lang = Memo.get('lang', 'ar');
  renderShell();
  S.homePath = await invoke('get_home_path').catch(() => '');
  invoke('get_workspaces', { force: false }).then((w) => (S.workspaces = w)).catch(() => {});
  showHome(true);
  const sessions = refreshSessions(false);
  await refreshState(false);
  Memo.set('theme', S.theme);
  Memo.set('lang', S.lang);
  showHome(true);
  poll();
  // Pick up a conversation that is still going on or needs an answer
  await sessions;
  const last = (S.sessions || []).find((x) => S.prefs && x.id === S.prefs.lastSessionId);
  if (last && ['working', 'waiting', 'waiting_reset'].includes(last.state) && S.mode === 'new' && !S.drafts.new) openChat(last.id);
}

boot();
