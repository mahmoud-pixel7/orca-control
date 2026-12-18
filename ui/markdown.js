'use strict';

window.MD = (function () {
  function esc(s) {
    return String(s == null ? '' : s)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function inline(raw) {
    let s = esc(raw);
    const codes = [];
    s = s.replace(/`([^`\n]+)`/g, (_, c) => {
      codes.push(c);
      return `\u0000C${codes.length - 1}\u0000`;
    });
    s = s.replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
    s = s.replace(/(^|[\s(])\*([^*\n]+)\*(?=[\s).,!?:;،؛]|$)/g, '$1<em>$2</em>');
    s = s.replace(
      /\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g,
      '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>'
    );
    s = s.replace(/\u0000C(\d+)\u0000/g, (_, i) => `<code>${codes[Number(i)]}</code>`);
    return s;
  }

  function codeBlock(lang, code, copyLabel) {
    const l = esc((lang || '').split(/\s+/)[0] || 'text');
    return (
      '<div class="code-block"><div class="code-top"><span>' +
      l +
      '</span><button class="copy-btn" data-copy type="button">' +
      esc(copyLabel || 'Copy') +
      '</button></div><pre><code>' +
      esc(code) +
      '</code></pre></div>'
    );
  }

  function render(text, copyLabel) {
    const lines = String(text == null ? '' : text).replace(/\r\n?/g, '\n').split('\n');
    const out = [];
    let buf = [];
    let inCode = false;
    let codeLang = '';
    let codeBuf = [];

    function flush() {
      if (!buf.length) return;
      let html = '';
      let para = [];
      let listTag = null;
      let listItems = [];
      let quote = [];

      const flushPara = () => {
        if (!para.length) return;
        html += '<p>' + para.map(inline).join('<br>') + '</p>';
        para = [];
      };
      const flushList = () => {
        if (!listTag) return;
        html += `<${listTag}>` + listItems.map((li) => `<li>${inline(li)}</li>`).join('') + `</${listTag}>`;
        listTag = null;
        listItems = [];
      };
      const flushQuote = () => {
        if (!quote.length) return;
        html += '<blockquote>' + quote.map(inline).join('<br>') + '</blockquote>';
        quote = [];
      };

      for (const rawLine of buf) {
        const line = rawLine.replace(/\s+$/, '');
        const trimmed = line.trim();
        if (!trimmed) {
          flushPara();
          flushList();
          flushQuote();
          continue;
        }
        const h = trimmed.match(/^(#{1,6})\s+(.*)$/);
        const ul = line.match(/^\s*[-*•]\s+(.*)$/);
        const ol = line.match(/^\s*\d+[.)]\s+(.*)$/);
        const q = line.match(/^\s*>\s?(.*)$/);
        if (h) {
          flushPara();
          flushList();
          flushQuote();
          const lvl = Math.min(4, h[1].length + 1);
          html += `<h${lvl}>${inline(h[2])}</h${lvl}>`;
        } else if (ul) {
          flushPara();
          flushQuote();
          if (listTag && listTag !== 'ul') flushList();
          listTag = 'ul';
          listItems.push(ul[1]);
        } else if (ol) {
          flushPara();
          flushQuote();
          if (listTag && listTag !== 'ol') flushList();
          listTag = 'ol';
          listItems.push(ol[1]);
        } else if (q) {
          flushPara();
          flushList();
          quote.push(q[1]);
        } else {
          flushList();
          flushQuote();
          para.push(trimmed);
        }
      }
      flushPara();
      flushList();
      flushQuote();
      out.push(html);
      buf = [];
    }

    for (const line of lines) {
      if (/^\s*```/.test(line)) {
        if (!inCode) {
          flush();
          inCode = true;
          codeLang = line.trim().slice(3).trim();
          codeBuf = [];
        } else {
          out.push(codeBlock(codeLang, codeBuf.join('\n'), copyLabel));
          inCode = false;
          codeBuf = [];
        }
        continue;
      }
      if (inCode) codeBuf.push(line);
      else buf.push(line);
    }
    if (inCode) out.push(codeBlock(codeLang, codeBuf.join('\n'), copyLabel));
    flush();
    return out.join('');
  }

  return { esc, render };
})();
