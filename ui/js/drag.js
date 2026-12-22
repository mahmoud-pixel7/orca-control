'use strict';

/* Sorting the agents by hand. Any list marked `data-sort`, with a `data-sort-id` on each item, can be
   dragged into another order (or moved with Alt + arrows). All lists share one order, kept in the
   preferences. Pointer events, because the window itself takes the browser's own drag and drop. */

const Sort = { box: null, item: null, from: null, start: null, live: false, dropped: false };

const sortItems = (box) => $$('[data-sort-id]', box);
const sortIds = (box) => sortItems(box).map((x) => x.dataset.sortId);

/** The whole order after one list was rearranged. Agents that list does not show keep their places. */
function mergedOrder(ids) {
  const state = S.state || {};
  const known = ((S.prefs && S.prefs.agentOrder) || []).concat(
    (state.agents || []).map((a) => orderKey(a.id)),
    ((state.limits && state.limits.providers) || []).map((p) => orderKey(p.id))
  );
  const moved = [...new Set(ids.map(orderKey))];
  const next = [...moved];
  return [...new Set(known.concat(moved))].map((id) => (moved.includes(id) ? next.shift() : id));
}

function saveOrder(ids) {
  const saving = savePrefs({ agentOrder: mergedOrder(ids) });
  renderLimits();
  renderHome();
  if (S.mode === 'chat' && S.detail) renderMembers();
  return saving;
}

/** Where an item belongs on the page, whatever it is doing on its way there. */
function homeOf(el) {
  const box = Sort.box.getBoundingClientRect();
  return { x: box.left + Sort.box.clientLeft + el.offsetLeft, y: box.top + Sort.box.clientTop + el.offsetTop, w: el.offsetWidth, h: el.offsetHeight };
}

function glide(el, dx, dy) {
  if ((!dx && !dy) || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], { duration: 170, easing: 'cubic-bezier(.2, 0, 0, 1)' });
}

function follow(e) {
  const at = homeOf(Sort.item);
  Sort.item.style.transform = `translate(${e.clientX - Sort.start.dx - at.x}px, ${e.clientY - Sort.start.dy - at.y}px)`;
}

function sortMove(e) {
  if (!Sort.item) return;
  if (!Sort.live) {
    if (Math.hypot(e.clientX - Sort.start.x, e.clientY - Sort.start.y) < 6) return;
    Sort.live = true;
    S.sorting = Sort.box;
    closePopover();
    Sort.box.classList.add('sorting');
    Sort.item.classList.add('held');
  }
  const items = sortItems(Sort.box);
  const mine = items.indexOf(Sort.item);
  const own = homeOf(Sort.item);
  const over = items.find((el) => {
    const r = homeOf(el);
    return el !== Sort.item && e.clientX >= r.x && e.clientX <= r.x + r.w && e.clientY >= r.y && e.clientY <= r.y + r.h;
  });
  if (over) {
    const r = homeOf(over);
    const later = items.indexOf(over) > mine;
    const sameRow = Math.abs(r.y - own.y) < r.h / 2;
    // Beside a wider one, wait until the pointer would be inside the new place, or they swap back and forth
    const toRight = later === (document.documentElement.dir !== 'rtl');
    const past = !sameRow || (toRight ? e.clientX >= r.x + r.w - own.w : e.clientX <= r.x + own.w);
    if (past) {
      const before = new Map(items.map((el) => [el, homeOf(el)]));
      Sort.box.insertBefore(Sort.item, later ? over.nextSibling : over);
      for (const el of items) {
        if (el === Sort.item) continue;
        const now = homeOf(el);
        glide(el, before.get(el).x - now.x, before.get(el).y - now.y);
      }
    }
  }
  follow(e);
}

function sortEnd(keep) {
  const { box, item, from, live } = Sort;
  Object.assign(Sort, { box: null, item: null, from: null, start: null, live: false });
  if (!live) return;
  // The button under the pointer must not take the release for a click
  Sort.dropped = true;
  const at = item.getBoundingClientRect();
  item.style.transform = '';
  item.classList.remove('held');
  box.classList.remove('sorting');
  S.sorting = null;
  const ids = sortIds(box);
  const changed = keep && box.isConnected && ids.some((id, i) => id !== from[i].dataset.sortId);
  if (!changed) from.forEach((el) => box.append(el));
  if (changed) saveOrder(ids);
  else renderShell();
  // Drawn again by now: the new element settles where the old one was let go
  const next = $$('[data-sort-id]').find((el) => el.dataset.sortId === item.dataset.sortId && el.className === item.className);
  if (!next) return;
  const rest = next.getBoundingClientRect();
  glide(next, at.left - rest.left, at.top - rest.top);
}

document.addEventListener('pointerdown', (e) => {
  Sort.dropped = false;
  const item = e.button === 0 && e.isPrimary && e.target.closest('[data-sort] [data-sort-id]');
  if (!item || Sort.item) return;
  const box = item.closest('[data-sort]');
  if (sortItems(box).length < 2) return;
  const r = item.getBoundingClientRect();
  Object.assign(Sort, { box, item, from: sortItems(box), start: { x: e.clientX, y: e.clientY, dx: e.clientX - r.left, dy: e.clientY - r.top }, live: false });
});
document.addEventListener('pointermove', (e) => {
  if (Sort.item && !e.buttons) { // let go outside the window
    sortEnd(true);
    Sort.dropped = false;
    return;
  }
  sortMove(e);
});
document.addEventListener('pointerup', () => {
  if (Sort.item) sortEnd(true);
  setTimeout(() => (Sort.dropped = false));
});
document.addEventListener('pointercancel', () => Sort.item && sortEnd(false));
window.addEventListener('blur', () => Sort.item && sortEnd(false));

document.addEventListener(
  'click',
  (e) => {
    if (!Sort.dropped) return;
    e.preventDefault();
    e.stopPropagation();
  },
  true
);

document.addEventListener(
  'keydown',
  (e) => {
    if (e.key === 'Escape' && Sort.live) {
      e.preventDefault();
      e.stopPropagation();
      return sortEnd(false);
    }
    const item = e.altKey && !e.ctrlKey && !e.metaKey && /^Arrow/.test(e.key) && e.target.closest && e.target.closest('[data-sort] [data-sort-id]');
    if (!item) return;
    e.preventDefault(); // Alt + arrow would leave the page
    const ids = sortIds(item.closest('[data-sort]'));
    const forward = e.key === 'ArrowDown' || e.key === (document.documentElement.dir === 'rtl' ? 'ArrowLeft' : 'ArrowRight');
    const at = ids.indexOf(item.dataset.sortId);
    const to = at + (forward ? 1 : -1);
    if (to < 0 || to >= ids.length) return;
    ids.splice(to, 0, ids.splice(at, 1)[0]);
    saveOrder(ids);
  },
  true
);
