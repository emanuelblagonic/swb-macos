// The left end, the width and the top of each word (with tabs: of each character) and box.
(() => { const out = []; const r = v => Math.round(v * 100) / 100;
for (const c of document.querySelectorAll('.c')) { const o = c.getBoundingClientRect(); const parts = [];
  const w = document.createTreeWalker(c, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT); let n;
  while ((n = w.nextNode())) { if (n.nodeType === 1) { if (/^(STYLE|BR|WBR|svg)$/.test(n.tagName)) continue; const b = n.getBoundingClientRect(); parts.push('<' + n.tagName.toLowerCase() + ' ' + [b.left - o.left, b.width, b.top - o.top].map(r) + '>'); continue; }
    if (n.parentNode.tagName === 'STYLE' || n.parentNode.tagName === 'TEXTAREA') continue;
    const re = c.matches(".t") ? /[^\n]/gu : /[^ \t\n]+/g; let m;
    while ((m = re.exec(n.data))) { const g = document.createRange(); g.setStart(n, m.index); g.setEnd(n, m.index + m[0].length); const b = g.getClientRects(); parts.push(m[0] + ' ' + [...b].map(q => [q.left - o.left, q.width, q.top - o.top].map(r)).join('/')); } }
  out.push(c.dataset.n + ' = ' + parts.join(' | ')); }
return out.join('\n'); })()
