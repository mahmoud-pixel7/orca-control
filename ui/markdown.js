'use strict';

/* Turns an agent's Markdown into safe HTML. Everything is escaped first; only our own tags get in. */
window.MD = (function () {
  const esc = (s) =>
    String(s == null ? '' : s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');

  function parseAttrs(raw) {
    const attrs = {};
    const re = /([a-zA-Z_-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
    let m;
    while ((m = re.exec(raw)) !== null) {
      attrs[m[1].toLowerCase()] = m[2] != null ? m[2] : m[3] || '';
    }
    return attrs;
  }

  function matchVisualLine(line) {
    const t = String(line || '').trim();
    const orca = t.match(/^::orca-visual\{([^}\n]*)\}$/);
    if (orca) {
      const a = parseAttrs(orca[1]);
      if (a.file) return { kind: 'orca', file: a.file.trim(), title: (a.title || '').trim() };
    }
    const embed = t.match(/^<agent-embed\b([^>\n]*?)(?:\/>|>\s*<\/agent-embed>)$/i);
    if (embed) {
      const a = parseAttrs(embed[1]);
      if (a.src) return { kind: 'embed', src: a.src.trim(), title: (a.title || '').trim() };
    }
    return null;
  }

  function isImagePath(src) {
    const clean = String(src || '').split(/[?#]/)[0].trim().toLowerCase();
    return /\.(png|jpe?g|gif|webp|avif|bmp|svg)$/.test(clean) || clean.startsWith('data:image/');
  }

  function isAudioPath(src) {
    const clean = String(src || '').split(/[?#]/)[0].trim().toLowerCase();
    return /\.(wav|mp3|ogg|opus|m4a|aac|flac)$/.test(clean) || clean.startsWith('data:audio/');
  }

  function isVideoPath(src) {
    const clean = String(src || '').split(/[?#]/)[0].trim().toLowerCase();
    return /\.(mp4|m4v|webm|mov|mkv|ogv)$/.test(clean) || clean.startsWith('data:video/');
  }

  function isLocalFileLink(rawPath) {
    const p = String(rawPath || '').trim().replace(/^<|>$/g, '');
    if (!p || p.startsWith('#') || /^(https?:|mailto:|tel:|javascript:|data:)/i.test(p)) return false;
    if (/^(file:\/\/|[a-zA-Z]:[\\/]|\/|\.\.?[\\/])/.test(p)) return true;
    const clean = p.split(/[?#]/)[0];
    return /\.[a-zA-Z0-9]{1,8}$/.test(clean);
  }

  function matchMediaLine(line) {
    const t = String(line || '').trim();
    const m = t.match(/^!\[([^\]\n]*)\]\(([^)\n]+?)(?:\s+"[^"]*")?\)$/);
    if (!m) return null;
    const src = m[2].trim().replace(/^<|>$/g, '');
    if (isAudioPath(src)) return { kind: 'audio', src, alt: m[1].trim() };
    if (isVideoPath(src)) return { kind: 'video', src, alt: m[1].trim() };
    return null;
  }

  const FILE_LINK_IC = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><polyline points="14 2 14 8 20 8"/></svg>';

  function inline(raw) {
    const kept = [];
    const keep = (html) => `\u0000${kept.push(html) - 1}\u0000`;
    let s = String(raw).replace(/\u0000/g, '');
    s = s.replace(/(`+)(.+?)\1(?!`)/g, (_, _t, c) => keep(`<code>${esc(c.trim() || c)}</code>`));
    // Markdown images & inline audio/video: web images render directly; local media are hydrated safely by chat.js
    s = s.replace(/!\[([^\]\n]*)\]\(([^)\n]+?)(?:\s+"[^"]*")?\)/g, (_, alt, rawSrc) => {
      const src = rawSrc.trim().replace(/^<|>$/g, '');
      if (isAudioPath(src)) {
        return keep(`<span class="chat-media chat-audio inline" data-local-media="audio" data-media-src="${esc(src)}" data-media-title="${esc(alt.trim())}"></span>`);
      }
      if (isVideoPath(src)) {
        return keep(`<span class="chat-media chat-video inline" data-local-media="video" data-media-src="${esc(src)}" data-media-title="${esc(alt.trim())}"></span>`);
      }
      if (/^(https?:\/\/|data:image\/)/i.test(src)) {
        return keep(`<span class="chat-img-wrap"><img class="chat-img" src="${esc(src)}" alt="${esc(alt)}" loading="lazy"></span>`);
      }
      if (isImagePath(src)) {
        return keep(`<span class="chat-img-wrap" data-local-img="${esc(src)}"><img class="chat-img" alt="${esc(alt)}" loading="lazy"></span>`);
      }
      return keep(`<code title="${esc(src)}">${esc(alt || src)}</code>`);
    });
    s = s.replace(/\[([^\]\n]+)\]\((https?:\/\/[^\s)]+(?:\([^\s)]*\)[^\s)]*)*)(?:\s+"[^"]*")?\)/g, (_, label, url) =>
      keep(`<a href="${esc(url)}" title="${esc(url)}">${esc(label)}</a>`)
    );
    // A link to a local file on disk: clickable button to open (or reveal if executable)
    s = s.replace(/\[([^\]\n]+)\]\(([^)\n]+)\)/g, (_, label, rawPath) => {
      const path = rawPath.trim().replace(/^<|>$/g, '');
      if (isLocalFileLink(path)) {
        return keep(`<button class="file-link" data-open-local-file="${esc(path)}" title="${esc(path)}" type="button">${FILE_LINK_IC}<span>${esc(label)}</span></button>`);
      }
      return keep(`<code title="${esc(path)}">${esc(label)}</code>`);
    });
    s = s.replace(/https?:\/\/[^\s<>"'`\u0000]+[^\s<>"'`\u0000.,;:!?)\]،؛؟]/g, (url) => keep(`<a href="${esc(url)}">${esc(url)}</a>`));
    s = esc(s)
      .replace(/\*\*(?=\S)(.+?)(?<=\S)\*\*/g, '<strong>$1</strong>')
      .replace(/(^|[^\w*])\*(?=[^\s*])([^*\n]+?)(?<=\S)\*(?!\w)/g, '$1<em>$2</em>')
      .replace(/~~(?=\S)(.+?)~~/g, '<del>$1</del>');
    // Kept pieces can sit inside each other (code in a link label)
    for (let i = 0; i < 3 && s.includes('\u0000'); i++) s = s.replace(/\u0000(\d+)\u0000/g, (_, n) => kept[Number(n)]);
    return s;
  }

  const code = (lang, text, copy) =>
    `<div class="code"><header><span>${esc(lang.split(/\s+/)[0])}</span>` +
    `<button class="btn sm quiet" data-copy type="button">${esc(copy)}</button></header><pre><code>${esc(text)}</code></pre></div>`;

  const cells = (line) =>
    line
      .trim()
      .replace(/^\||\|$/g, '')
      .split(/(?<!\\)\|/)
      .map((c) => c.trim().replace(/\\\|/g, '|'));
  const ITEM = /^(\s*)([-*•+]|\d+[.)])\s+(.*)$/;
  const FENCE = /^(\s*)(`{3,}|~{3,})(.*)$/;

  function list(lines) {
    const base = lines[0].match(ITEM)[1].length;
    const ordered = /\d/.test(lines[0].match(ITEM)[2]);
    const items = [];
    for (const line of lines) {
      const m = line.match(ITEM);
      if (m && m[1].length <= base + 1) items.push({ text: m[3], sub: [] });
      else items[items.length - 1].sub.push(line);
    }
    const start = ordered ? parseInt(lines[0].trim(), 10) : 1;
    const tag = ordered ? 'ol' : 'ul';
    const body = items
      .map(({ text, sub }) => {
        const task = text.match(/^\[([ xX])\]\s+(.*)$/);
        const head = task
          ? `<input type="checkbox" disabled${task[1] === ' ' ? '' : ' checked'}>${inline(task[2])}`
          : inline(text);
        const at = sub.findIndex((l) => ITEM.test(l));
        const more = (at < 0 ? sub : sub.slice(0, at)).map((l) => `<br>${inline(l.trim())}`).join('');
        return `<li${task ? ' class="task"' : ''}>${head}${more}${at < 0 ? '' : list(sub.slice(at))}</li>`;
      })
      .join('');
    return `<${tag}${start > 1 ? ` start="${start}"` : ''}>${body}</${tag}>`;
  }

  function render(text, copy) {
    const lines = String(text == null ? '' : text).replace(/\r\n?/g, '\n').split('\n');
    const out = [];
    let i = 0;
    const special = (l, next) =>
      !l.trim() || FENCE.test(l) || !!matchVisualLine(l) || !!matchMediaLine(l) || /^\s*#{1,6}\s+\S/.test(l) || /^\s*>/.test(l) || ITEM.test(l) ||
      /^\s*([-*_])(\s*\1){2,}\s*$/.test(l) || (l.includes('|') && isRule(next));
    const isRule = (l) => !!l && l.includes('-') && l.includes('|') && /^[\s|:-]+$/.test(l);

    while (i < lines.length) {
      const line = lines[i];
      const fence = line.match(FENCE);
      const vis = matchVisualLine(line);
      const media = matchMediaLine(line);
      if (!line.trim()) {
        i++;
      } else if (media) {
        out.push(
          `<div class="chat-media chat-${media.kind}" data-local-media="${media.kind}" data-media-src="${esc(media.src)}" data-media-title="${esc(media.alt)}"></div>`
        );
        i++;
      } else if (vis) {
        if (vis.kind === 'orca') {
          out.push(
            `<div class="visual-box" data-visual-kind="orca" data-visual-file="${esc(vis.file)}" data-visual-title="${esc(vis.title)}"></div>`
          );
        } else {
          out.push(
            `<div class="visual-box" data-visual-kind="embed" data-visual-src="${esc(vis.src)}" data-visual-title="${esc(vis.title)}"></div>`
          );
        }
        i++;
      } else if (fence) {
        const body = [];
        const pad = fence[1].length;
        for (i++; i < lines.length; i++) {
          const end = lines[i].trim();
          if (end.startsWith(fence[2]) && !end.replace(new RegExp(`^\\${fence[2][0]}+`), '')) break;
          body.push(lines[i].slice(0, pad).trim() ? lines[i] : lines[i].slice(pad));
        }
        i++;
        out.push(code(fence[3].trim(), body.join('\n'), copy || 'Copy'));
      } else if (/^\s*#{1,6}\s+\S/.test(line)) {
        const [, marks, title] = line.trim().match(/^(#{1,6})\s+(.*?)\s*#*$/);
        const level = Math.min(5, marks.length + 1);
        out.push(`<h${level}>${inline(title)}</h${level}>`);
        i++;
      } else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
        out.push('<hr>');
        i++;
      } else if (line.includes('|') && isRule(lines[i + 1])) {
        const head = cells(line);
        const rows = [];
        for (i += 2; i < lines.length && lines[i].includes('|') && lines[i].trim(); i++) rows.push(cells(lines[i]));
        out.push(
          `<div class="table"><table><thead><tr>${head.map((c) => `<th>${inline(c)}</th>`).join('')}</tr></thead><tbody>` +
            rows.map((r) => `<tr>${head.map((_, k) => `<td>${inline(r[k] || '')}</td>`).join('')}</tr>`).join('') +
            '</tbody></table></div>'
        );
      } else if (/^\s*>/.test(line)) {
        const body = [];
        for (; i < lines.length && /^\s*>/.test(lines[i]); i++) body.push(lines[i].replace(/^\s*>\s?/, ''));
        out.push(`<blockquote>${render(body.join('\n'), copy)}</blockquote>`);
      } else if (ITEM.test(line)) {
        const body = [];
        const ordered = /\d/.test(line.match(ITEM)[2]);
        const base = line.match(ITEM)[1].length;
        for (; i < lines.length; i++) {
          const m = lines[i].match(ITEM);
          if (!lines[i].trim()) {
            // A blank line stays inside the list only when the list goes on after it
            const next = lines[i + 1] || '';
            if (ITEM.test(next) && /\d/.test(next.match(ITEM)[2]) === ordered) continue;
            break;
          }
          if (m ? m[1].length <= base + 1 && /\d/.test(m[2]) !== ordered : FENCE.test(lines[i]) || !/^\s/.test(lines[i])) break;
          body.push(lines[i]);
        }
        out.push(list(body));
      } else {
        const body = [line.trim()];
        for (i++; i < lines.length && !special(lines[i], lines[i + 1]); i++) body.push(lines[i].trim());
        out.push(`<p>${body.map(inline).join('<br>')}</p>`);
      }
    }
    return out.join('');
  }

  return { esc, inline, render };
})();
