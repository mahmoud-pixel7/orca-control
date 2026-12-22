'use strict';

/* Choosing who a message is for: `@` in a room opens a list of its members. */

const MENTION_ALIASES = {
  claude: ['كلود'],
  codex: ['كودكس', 'كوديكس'],
  antigravity: ['انتيجرافيتي', 'أنتيجرافيتي'],
  opencode: ['اوبن', 'أوبن'],
  opencode2: ['اوبن', 'أوبن'],
  hermes: ['هيرمس', 'هيرميس'],
  gemini: ['جيميناي', 'جيمني'],
};
const EVERYONE = ['all', 'everyone', 'الكل', 'الجميع'];
const WORD = /[\p{L}\p{N}_]/u;

/** Members named in a text, by the same rules the backend uses. Empty when it is for everyone. */
function mentionedIn(text, members) {
  const low = String(text || '').toLowerCase();
  const names = members
    .flatMap((p) => [p.agent, p.name || agentName(p.agent), ...(p.agent.startsWith('opencode') ? [] : MENTION_ALIASES[p.agent] || [])].map((n) => [n.toLowerCase(), p]))
    .sort((a, b) => b[0].length - a[0].length);
  const found = [];
  for (let at = low.indexOf('@'); at >= 0; at = low.indexOf('@', at + 1)) {
    const rest = low.slice(at + 1);
    const ends = (name) => rest.startsWith(name) && !WORD.test(rest[name.length] || ' ');
    if (!WORD.test(low[at - 1] || ' ') && EVERYONE.some(ends)) return [];
    const hit = names.find(([name]) => ends(name));
    if (hit && !found.includes(hit[1])) found.push(hit[1]);
  }
  return found;
}

const Mention = { items: [], at: 0, from: 0 };

/** Who can be addressed here: a room's members, or the agents picked on the start page. */
function mentionMembers() {
  if (S.mode === 'chat') return S.detail && S.detail.isRoom ? inOrder(S.detail.participants, (p) => p.agent) : [];
  return S.picked.length > 1 ? inOrder(S.picked, (p) => p.agent).map((p) => ({ agent: p.agent, name: agentName(p.agent), active: true })) : [];
}

function closeMentions() {
  Mention.items = [];
  const box = $('#mention');
  if (box) box.hidden = true;
}

function suggestMentions() {
  const field = $('#field');
  const members = mentionMembers();
  const before = field.value.slice(0, field.selectionStart);
  const typed = /(^|[^\p{L}\p{N}_])@([\p{L}\p{N}_]*)$/u.exec(before);
  if (!typed || !members.length || field.selectionStart !== field.selectionEnd) return closeMentions();
  const q = typed[2].toLowerCase();
  const fits = (names) => names.some((n) => n.toLowerCase().replace(/\s+/g, '').startsWith(q));
  const items = members
    .filter((p) => fits([p.agent, p.name, ...(MENTION_ALIASES[p.agent] || [])]))
    .map((p) => ({ id: p.agent, name: p.name, note: p.working ? t('working') : '' }));
  if (members.length > 1 && fits(EVERYONE)) items.push({ id: 'all', name: t('everyone'), note: '' });
  // Already written in full: nothing left to suggest
  if (!items.length || (items.length === 1 && items[0].id === q)) return closeMentions();
  Mention.items = items;
  Mention.from = before.length - q.length;
  Mention.at = 0;
  renderMentions();
}

function renderMentions() {
  const box = $('#mention');
  box.hidden = false;
  box.setAttribute('aria-label', t('mentionHint'));
  paint(
    box,
    Mention.items
      .map(
        (x, i) =>
          `<button role="option" aria-selected="${i === Mention.at}" data-mention="${esc(x.id)}" tabindex="-1" type="button">` +
          `${x.id === 'all' ? '<span class="mark s">@</span>' : mark(x.id, 's')}<b>${esc(x.name)}</b><small dir="ltr">@${esc(x.id)}</small>${x.note ? `<small>${esc(x.note)}</small>` : ''}</button>`
      )
      .join('')
  );
}

function pickMention(id) {
  const field = $('#field');
  const end = field.selectionStart;
  const space = /^\s/.test(field.value.slice(end)) ? '' : ' ';
  field.setRangeText(id + space, Mention.from, end, 'end');
  closeMentions();
  field.focus();
  field.dispatchEvent(new Event('input'));
}

/** Keys that belong to the open list. Returns whether the key was used. */
function mentionKey(e) {
  if (!Mention.items.length || e.isComposing) return false;
  const move = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (move) {
    Mention.at = (Mention.at + move + Mention.items.length) % Mention.items.length;
    renderMentions();
  } else if ((e.key === 'Enter' && !e.shiftKey) || e.key === 'Tab') {
    pickMention(Mention.items[Mention.at].id);
  } else if (e.key === 'Escape') {
    closeMentions();
  } else return false;
  e.preventDefault();
  return true;
}

/** The `@` button: writes the sign and opens the list. */
function openMentions() {
  const field = $('#field');
  field.focus();
  const at = field.selectionStart;
  const pad = at && !/\s/.test(field.value[at - 1]) ? ' ' : '';
  field.setRangeText(`${pad}@`, at, field.selectionEnd, 'end');
  field.dispatchEvent(new Event('input'));
}

// `mousedown` comes before the box loses focus, which would close the list
document.addEventListener('mousedown', (e) => {
  const el = e.target.closest('[data-mention]');
  if (!el) return;
  e.preventDefault();
  pickMention(el.dataset.mention);
});
