'use strict';

/* Start screen: who works, on what, in which folder. */

function defaultPick() {
  const agents = shownAgents();
  if (!agents.length) return;
  const usable = (id) => agents.some((a) => a.id === id && a.available);
  S.picked = S.picked.filter((p) => usable(p.agent));
  if (!S.picked.length) {
    const first = agents.find((a) => a.available && a.default) || agents.find((a) => a.available);
    if (first) S.picked = [{ agent: first.id, model: '', effort: '', role: 'lead' }];
  }
  if (S.picked.length && !S.picked.some((p) => p.role === 'lead')) S.picked[0].role = 'lead';
}

function savePick() {
  Memo.set('picked', S.picked);
  Memo.set('roomMode', S.roomMode);
  Memo.set('autoRun', S.autoRun);
}

const ROOM_MODES = ['team', 'equal', 'parallel'];
const MODE_HINT = { team: 'teamHint', equal: 'equalHint', parallel: 'directHint' };

const folderName = (path) => String(path || '').replace(/[\\/]+$/, '').split(/[\\/]/).pop() || path;

function agentCard(a) {
  const on = S.picked.some((p) => p.agent === a.id);
  const prov = providerOf(a.id);
  const pair = limitPair(prov);
  const foot = !a.available ? esc(t('signin')) : pair.length ? limitCells(pair) : esc(t('ready'));
  return (
    `<button class="agent-card" data-agent="${agentKey(a.id)}" data-pick-agent="${esc(a.id)}" data-sort-id="${esc(a.id)}" title="${esc(t('dragHint'))}" data-focus="pick-${esc(a.id)}" aria-pressed="${on}"${a.available ? '' : ' disabled'} type="button">` +
    `${mark(a.id)}<b>${esc(a.name)}</b><span class="tick">${IC.check}</span><span class="foot${prov && prov.stale ? ' stale' : ''}">${foot}</span></button>`
  );
}

function homeTop() {
  const agents = shownAgents();
  const hiddenCount = installedAgents().length - agents.length;
  const many = S.picked.length > 1;
  const team = many && S.roomMode === 'team';
  const together = many && S.roomMode !== 'parallel';
  let html = `<header><h1>${esc(t(many ? 'homeTitleRoom' : 'homeTitle'))}</h1><p>${esc(t(many ? MODE_HINT[S.roomMode] : 'homeHint'))}</p></header>`;
  if (S.state && !orcaUp() && orcaStarting()) {
    html += `<div class="notice"><span class="spin s"></span><p>${esc(t('orcaOpening'))}</p></div>`;
  } else if (S.state && !orcaUp()) {
    html +=
      `<div class="notice"><span class="dot bad"></span><p class="grow">${esc(t('orcaDownHome'))}</p>` +
      `<button class="btn sm primary" data-act="start-headless" type="button">${IC.play} ${esc(t('startOrca'))}</button></div>`;
  }
  if (!agents.length) {
    return html + (S.state && !orcaUp() ? '' : `<div class="notice"><span class="spin s"></span><p>${esc(t('loadingAgents'))}</p></div>`);
  }
  html += `<div class="agents" data-sort role="group" aria-label="${esc(t('agents'))}">${agents.map(agentCard).join('')}</div>` +
    `<button class="btn sm quiet which" data-pop="agents" data-focus="which-agents" type="button">${IC.gear} ${esc(t(hiddenCount ? 'whichAgentsN' : 'whichAgents', hiddenCount))}</button>`;
  if (S.picked.length) {
    html += '<div class="team">';
    if (many) {
      const modes = ROOM_MODES
        .map((m) => `<button data-room-mode="${m}" data-focus="mode-${m}" aria-pressed="${S.roomMode === m}" type="button">${esc(t('mode_' + m))}</button>`)
        .join('');
      html +=
        `<div class="team-top"><div class="tabs" role="group">${modes}</div>` +
        (together ? `<label class="check"><input type="checkbox" id="autoRun" data-focus="autorun"${S.autoRun ? ' checked' : ''}> ${esc(t('autoRun'))}</label>` : '') +
        '</div>';
    }
    html += inOrder(S.picked, (p) => p.agent)
      .map(
        (p) =>
          `<div class="team-row">${mark(p.agent, 's')}<b>${esc(agentName(p.agent))}</b>` +
          (team
            ? `<button class="role" data-lead="${esc(p.agent)}" data-focus="lead-${esc(p.agent)}" aria-pressed="${p.role === 'lead'}" type="button">${esc(t(p.role === 'lead' ? 'roleLead' : 'makeLead'))}</button>`
            : '') +
          `${modelPickers(p, 'home')}</div>`
      )
      .join('');
    html += '</div>';
  }
  return html;
}

function homeTools() {
  return (
    `<button class="folder" data-pop="folder" data-focus="folder" title="${esc(S.workspace)}" type="button">${IC.folder}<span dir="ltr">${esc(folderName(S.workspace))}</span>${IC.down}</button>`
  );
}

/** Refreshes the start screen without touching the text being written. */
function renderHome() {
  if (S.mode !== 'new') return;
  if (!$('#home')) return;
  defaultPick();
  if (!S.workspace && S.prefs) S.workspace = S.prefs.lastWorkspace || S.homePath;
  paint($('#homeTop'), homeTop());
  paint($('#tools'), homeTools());
  syncSend();
  for (const p of S.picked) {
    const before = S.models[p.agent];
    ensureModels(p.agent).then((now) => {
      keepKnownModel(p);
      if (now !== before) renderHome();
    });
  }
}

function composerHtml(placeholder) {
  return (
    `<div class="composer" id="composerBox"><div class="mention" id="mention" role="listbox" hidden></div><div class="queue" id="queue"></div>` +
    `<div class="quote-bar" id="quoteBar"></div><div class="att-strip" id="attStrip"></div>` +
    `<textarea id="field" class="any" rows="1" placeholder="${esc(placeholder)}" aria-label="${esc(placeholder)}"></textarea>` +
    `<div class="composer-bar"><div class="tools" id="tools"></div>` +
    `<button class="icon-btn" data-act="attach-pick" title="${esc(t('attach'))}" aria-label="${esc(t('attach'))}" type="button">${IC.clip}</button>` +
    `<span class="mic-slot" id="micSlot"></span><span class="row" id="sendSlot"></span></div></div>`
  );
}

const chatKey = () => (S.mode === 'new' ? 'new' : S.currentId);
const fieldMax = () => (S.mode === 'new' ? 260 : 220);

function currentAttachments(key) {
  const k = key || chatKey();
  return S.attachments[k] || [];
}

function renderAttachments() {
  const strip = $('#attStrip');
  if (!strip) return;
  const list = currentAttachments();
  if (!list.length) {
    paint(strip, '');
    return;
  }
  paint(
    strip,
    list
      .map((a, idx) => {
        const thumb = a.isImage && a.previewUrl
          ? `<img class="att-thumb" src="${esc(a.previewUrl)}" alt="">`
          : `<span class="att-ic">${IC.files}</span>`;
        return (
          `<span class="att-chip" title="${esc(a.path || a.name)}">${thumb}` +
          `<span class="att-name" dir="ltr">${esc(a.name)}</span>` +
          `<button class="icon-btn att-del" data-remove-att="${idx}" title="${esc(t('attachRemove'))}" aria-label="${esc(t('attachRemove'))}" type="button">${IC.x}</button></span>`
        );
      })
      .join('')
  );
}

function renderQuoteBar() {
  const bar = $('#quoteBar');
  if (!bar) return;
  const q = S.quotes[chatKey()];
  if (!q || !q.text) {
    paint(bar, '');
    return;
  }
  paint(
    bar,
    `<div class="quote-card"><span class="quote-mark">${IC.quote}</span>` +
    `<div class="quote-body"><small>${esc(q.author ? `${t('quotingLabel')} · ${q.author}` : t('quotingLabel'))}</small>` +
    `<p class="any">${esc(q.text)}</p></div>` +
    `<button class="icon-btn" data-act="clear-quote" title="${esc(t('clearQuote'))}" aria-label="${esc(t('clearQuote'))}" type="button">${IC.x}</button></div>`
  );
}

function composeWithQuote(text, key) {
  const q = S.quotes[key];
  if (!q || !q.text) return text;
  const quoted = q.text
    .split(/\r?\n/)
    .map((l) => `> ${l}`)
    .join('\n');
  return text ? `${quoted}\n\n${text}` : quoted;
}

function pushAttachments(key, items) {
  if (!Array.isArray(items) || !items.length) return;
  const list = (S.attachments[key] = S.attachments[key] || []);
  for (const it of items) {
    if (!it || !it.path) continue;
    if (list.some((x) => x.path === it.path)) continue;
    list.push({
      path: it.path,
      name: it.name || folderName(it.path),
      isImage: !!it.isImage,
      sizeBytes: it.sizeBytes || 0,
      previewUrl: it.previewUrl || '',
    });
  }
  if (key === chatKey()) {
    renderAttachments();
    syncSend();
  }
}

function readFileAsDataUrl(file) {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result || ''));
    r.onerror = () => reject(new Error('READ_FAILED'));
    r.readAsDataURL(file);
  });
}

async function uploadBrowserFiles(fileList) {
  const files = Array.from(fileList || []);
  if (!files.length) return;
  const key = chatKey();
  const added = [];
  for (const file of files) {
    if (file.size > 15 * 1024 * 1024) {
      toast(t('attachTooBig'), true);
      continue;
    }
    try {
      const dataUrl = await readFileAsDataUrl(file);
      const name = file.name || (file.type && file.type.startsWith('image/') ? `pasted.${file.type.split('/')[1] || 'png'}` : 'attachment.bin');
      const res = await invoke('upload_attachment', { name, dataBase64: dataUrl });
      if (res && res.path) {
        res.previewUrl = res.isImage ? dataUrl : '';
        added.push(res);
      }
    } catch (err) {
      toast(friendlyError(err) || t('attachFailed'), true);
    }
  }
  pushAttachments(key, added);
}

async function pickAttachmentsDialog() {
  const key = chatKey();
  const initial = S.mode === 'chat' ? (S.detail && S.detail.workspacePath) || S.workspace : S.workspace;
  const items = await attempt(() => invoke('pick_attachments', { initial: initial || null }));
  if (!Array.isArray(items) || !items.length) return;
  for (const it of items) {
    if (it.isImage && it.path) {
      try {
        const imgRes = await invoke('read_chat_image', { sessionId: null, src: it.path, workspacePath: null });
        if (imgRes && imgRes.dataUrl) it.previewUrl = imgRes.dataUrl;
      } catch (_) {}
    }
  }
  pushAttachments(key, items);
}

function wireComposer() {
  const field = $('#field');
  field.value = S.drafts[chatKey()] || '';
  field.addEventListener('input', () => {
    saveDraft(chatKey(), field.value);
    autosize(field, fieldMax());
    syncSend();
    suggestMentions();
    if (S.mode === 'chat') renderTools();
  });
  field.addEventListener('click', suggestMentions);
  field.addEventListener('blur', closeMentions);
  field.addEventListener('paste', (e) => {
    const items = e.clipboardData && e.clipboardData.items;
    if (!items) return;
    const files = [];
    for (const it of items) {
      if (it.kind === 'file') {
        const f = it.getAsFile();
        if (f) files.push(f);
      }
    }
    if (files.length) {
      e.preventDefault();
      uploadBrowserFiles(files);
    }
  });
  field.addEventListener('keydown', (e) => {
    if (mentionKey(e)) return;
    if (e.key !== 'Enter' || e.shiftKey || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    sendNow();
  });
  const dropHost = $('#canvas');
  if (dropHost && !dropHost._dropWired) {
    dropHost._dropWired = true;
    let dragDepth = 0;
    dropHost.addEventListener('dragenter', (e) => {
      if (!e.dataTransfer || !Array.from(e.dataTransfer.types || []).includes('Files')) return;
      if (!$('#field')) return;
      e.preventDefault();
      dragDepth += 1;
      dropHost.classList.add('drop-active');
    });
    dropHost.addEventListener('dragover', (e) => {
      if (!e.dataTransfer || !Array.from(e.dataTransfer.types || []).includes('Files')) return;
      if (!$('#field')) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = 'copy';
    });
    dropHost.addEventListener('dragleave', () => {
      dragDepth = Math.max(0, dragDepth - 1);
      if (!dragDepth) dropHost.classList.remove('drop-active');
    });
    dropHost.addEventListener('drop', (e) => {
      dragDepth = 0;
      dropHost.classList.remove('drop-active');
      if (!$('#field')) return;
      const files = e.dataTransfer && e.dataTransfer.files;
      if (files && files.length) {
        e.preventDefault();
        uploadBrowserFiles(files);
      }
    });
  }
  autosize(field, fieldMax());
  renderQuoteBar();
  renderAttachments();
  renderMic();
  syncSend();
}

/** Adds text to a chat's box, on screen or saved for when that chat opens again. */
function putInBox(key, text, atCaret) {
  const field = $('#field');
  if (!field || chatKey() !== key) {
    saveDraft(key, [S.drafts[key], text].filter(Boolean).join('\n'));
    return;
  }
  if (atCaret) {
    const pad = field.selectionStart > 0 && !/\s/.test(field.value[field.selectionStart - 1]) ? ' ' : '';
    field.setRangeText(pad + text, field.selectionStart, field.selectionEnd, 'end');
  } else {
    field.value = [text, field.value].filter(Boolean).join('\n');
  }
  field.dispatchEvent(new Event('input'));
  field.focus();
}

function showHome(focus) {
  closePopover();
  S.mode = 'new';
  S.currentId = null;
  invoke('set_active_chat', { id: null }).catch(() => {});
  S.detail = null;
  $('#canvas').innerHTML = `<div class="home" id="home"><div class="home-in"><div class="home-in" id="homeTop"></div>${composerHtml(t('askPlaceholder'))}</div></div>`;
  wireComposer();
  renderHome();
  renderSidebar();
  renderApprovalBar();
  if (focus) $('#field').focus();
}

/** Sends what is in the box. While recording, the recording is written down first. */
function sendNow() {
  if (micHere()) return sendRecording();
  return S.mode === 'new' ? startConversation() : sendMessage();
}

const samePath = (a, b) => !!a && !!b && a.replace(/[\\/]+$/, '').toLowerCase() === b.replace(/[\\/]+$/, '').toLowerCase();
/** Another conversation whose agents are working in this folder right now. */
const busyInFolder = (path, exceptId) =>
  (S.sessions || []).find((x) => x.id !== exceptId && x.state === 'working' && samePath(x.workspacePath, path));

async function startConversation() {
  const rawPrompt = (S.drafts.new || '').trim();
  const prompt = composeWithQuote(rawPrompt, 'new');
  const atts = currentAttachments('new').slice();
  const attPaths = atts.map((a) => a.path);
  if (S.starting) return;
  if (!prompt && !attPaths.length) return toast(t('errEmpty'), true);
  if (!S.picked.length) return toast(t('errNoAgents'), true);
  if (!orcaUp()) return toast(t('errOrcaDown'), true);

  const other = busyInFolder(S.workspace);
  if (other && !(await confirmDialog({ title: t('folderBusyTitle'), body: t('folderBusyBody', other.title || ''), action: t('startAnyway') }))) return;

  S.starting = true;
  syncSend();
  const [first] = S.picked;
  const res = await attempt(() =>
    S.picked.length === 1
      ? invoke('launch_session', { agent: first.agent, workspace: S.workspace || null, prompt, model: first.model || null, effort: first.effort || null, attachments: attPaths.length ? attPaths : null })
      : invoke('create_room', {
          participants: S.picked.map((p) => ({ agent: p.agent, model: p.model || null, effort: p.effort || null, role: p.role === 'lead' ? 'lead' : 'advisor' })),
          workspace: S.workspace || null,
          prompt,
          mode: S.roomMode,
          autoExecute: S.roomMode !== 'parallel' && S.autoRun,
          attachments: attPaths.length ? attPaths : null,
        })
  );
  S.starting = false;
  if (!res) return syncSend();
  savePick();
  if ((S.drafts.new || '').trim() === rawPrompt) saveDraft('new', '');
  delete S.attachments.new;
  delete S.quotes.new;
  showWarnings(res);
  S.prefs = Object.assign({}, S.prefs, { lastWorkspace: S.workspace });
  addPending(res.id, prompt || atts.map((a) => a.name).join(', '), 0);
  refreshSessions(false);
  // The person may have moved on to another chat while this one was starting
  if (S.mode === 'new') openChat(res.id);
}
