'use strict';

/* Dictation through the Hex app. The text goes to the chat where recording started, even after switching away. */

function renderMic() {
  const slot = $('#micSlot');
  if (!slot) return;
  const h = S.hex;
  const mine = h.key === chatKey();
  if (h.state === 'recording' && mine) {
    paint(
      slot,
      `<button class="icon-btn" data-act="mic-cancel" title="${esc(t('micCancel'))}" aria-label="${esc(t('micCancel'))}" type="button">${IC.x}</button>` +
        `<button class="icon-btn mic on" data-act="mic" data-focus="mic" title="${esc(t('micStop'))}" type="button">${IC.stop}<span data-since="${h.startedAt}">${fmtElapsed(Date.now() - h.startedAt)}</span></button>`
    );
  } else if (h.state === 'transcribing' && mine) {
    paint(slot, `<span class="icon-btn" title="${esc(t('micTranscribing'))}"><span class="spin s"></span></span>`);
  } else {
    paint(slot, `<button class="icon-btn" data-act="mic" data-focus="mic" title="${esc(t('micTitle'))}" aria-label="${esc(t('micTitle'))}"${h.state === 'idle' ? '' : ' disabled'} type="button">${IC.mic}</button>`);
  }
}

function setMic(state, key) {
  S.hex = { state, key: key || null, startedAt: Date.now() };
  renderMic();
}

async function toggleMic() {
  const h = S.hex;
  if (h.state === 'transcribing') return;
  if (h.state === 'recording') {
    setMic('transcribing', h.key);
    const res = await attempt(() => invoke('hex_stop'));
    setMic('idle');
    if (!res) return;
    const text = String(res.transcript || '').trim();
    if (text) putInBox(h.key, text, true);
    else toast(t('errHexNoSpeech'), true);
    return;
  }
  setMic('recording', chatKey());
  if (!(await attempt(() => invoke('hex_start')))) setMic('idle');
}

function cancelMic() {
  setMic('idle');
  invoke('hex_cancel').catch(() => {});
}
