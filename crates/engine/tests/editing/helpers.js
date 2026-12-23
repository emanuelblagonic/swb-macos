// The helpers of the editing tests. The cases of `cases.json` were measured
// with the same functions in Chromium 159.

// A node as a path from the nearest element with an id: `#h/0/1`.
window.path = function (n) {
  if (!n) return 'null';
  if (n.id) return '#' + n.id;
  if (n.nodeType === 9) return 'doc';
  return path(n.parentNode) + '/' + [...n.parentNode.childNodes].indexOf(n);
};

// The selection: anchor and focus, one point if it is collapsed.
window.sel = function () {
  const s = getSelection();
  if (!s.rangeCount) return 'none';
  const a = path(s.anchorNode) + ':' + s.anchorOffset;
  const f = path(s.focusNode) + ':' + s.focusOffset;
  return a === f ? a : a + ' ' + f;
};

// Puts markup into `#h` and the selection at its marks: `|`, or `[` and `]`.
window.put = function (h) {
  const root = document.getElementById('h');
  root.innerHTML = h.replace(/[[\]|]/g, (c) => ({ '[': '\u0001', ']': '\u0002', '|': '\u0003' })[c]);
  let a = null;
  let f = null;
  const next = () => {
    const it = document.createTreeWalker(root, 4);
    let n;
    while ((n = it.nextNode())) {
      const m = n.data.search(/[\u0001-\u0003]/);
      if (m < 0) continue;
      const c = n.data[m];
      n.data = n.data.slice(0, m) + n.data.slice(m + 1);
      let pt = [n, m];
      if (!n.data) {
        const p = n.parentNode;
        const i = [...p.childNodes].indexOf(n);
        n.remove();
        pt = [p, i];
      }
      if (c === '\u0001') a = pt;
      else if (c === '\u0002') f = pt;
      else a = f = pt;
      return true;
    }
    return false;
  };
  while (next());
  root.focus();
  if (a) getSelection().setBaseAndExtent(a[0], a[1], (f || a)[0], (f || a)[1]);
};

// The markup of `#h`: text in quotes, the selection marked as in `put`, `_`
// for a no-break space.
window.show = function () {
  const root = document.getElementById('h');
  const s = getSelection();
  let marks = [];
  if (s.rangeCount && root.contains(s.anchorNode)) {
    const r = s.getRangeAt(0);
    marks = s.isCollapsed
      ? [[r.startContainer, r.startOffset, '|']]
      : [[r.startContainer, r.startOffset, '['], [r.endContainer, r.endOffset, ']']];
  }
  const at = (n, i) => marks.filter((m) => m[0] === n && m[1] === i).map((m) => m[2]).join('');
  const kids = (n) => {
    const c = [...n.childNodes];
    return c.map((k, i) => at(n, i) + ser(k)).join('') + at(n, c.length);
  };
  const ser = (n) => {
    if (n.nodeType === 3) {
      const text = [...n.data.split(''), ''].map((c, i) =>
        at(n, i) + (c === '\u00a0' ? '_' : c === '\n' ? '\\n' : c));
      return '"' + text.join('') + '"';
    }
    if (n.nodeType !== 1) return '<!>';
    const attrs = [...n.attributes].map((a) => ' ' + a.name + '=' + JSON.stringify(a.value));
    const end = ['br', 'hr', 'img', 'input'].includes(n.localName) ? '' : `</${n.localName}>`;
    return `<${n.localName}${attrs.join('')}>${kids(n)}${end}`;
  };
  return kids(root);
};

// Logs the events of editing at `target` into LOG.
window.LOG = [];
window.logev = function (target) {
  const range = (r) => path(r.startContainer) + ':' + r.startOffset + '-' + path(r.endContainer) + ':' + r.endOffset;
  const input = (e) => LOG.push([
    e.type, e.inputType, JSON.stringify(e.data),
    '[' + e.getTargetRanges().map(range).join() + ']',
    ...(e.cancelable ? ['c'] : []), ...(e.isComposing ? ['i'] : []), '@' + path(e.target), sel(),
  ].join(' '));
  for (const k of ['beforeinput', 'input']) target.addEventListener(k, input);
  for (const k of ['keydown', 'keypress', 'keyup']) {
    target.addEventListener(k, (e) => LOG.push(`${k} ${e.key} @${path(e.target)} ${sel()}`));
  }
  for (const k of ['textInput', 'compositionstart', 'compositionupdate', 'compositionend']) {
    target.addEventListener(k, (e) => LOG.push(`${k} ${JSON.stringify(e.data)} @${path(e.target)} ${sel()}`));
  }
  for (const k of ['beforecopy', 'copy', 'beforecut', 'cut', 'paste']) {
    target.addEventListener(k, (e) => LOG.push(`${k} @${path(e.target)} ${sel()}`));
  }
  document.addEventListener('selectionchange', () => LOG.push('selectionchange ' + sel()));
  new MutationObserver((l) => LOG.push('MO ' + [...new Set(l.map((m) => m.type))].join()))
    .observe(target === document ? document.body : target,
      { childList: true, characterData: true, subtree: true, attributes: true });
};
// The text of the host before and after the selection, without white space
// (a deletion may change its form).
window.plain=t=>t.replace(/[\s\u00a0]/g,'');
window.outside=function(){const root=document.getElementById('h'),s=getSelection();if(!s.rangeCount)return ['',''];const r=s.getRangeAt(0);if([r.startContainer,r.endContainer].some(n=>(n.closest?n:n.parentNode)?.closest('[contenteditable=false]')))return null;const a=document.createRange(),b=document.createRange();a.selectNodeContents(root);b.selectNodeContents(root);a.setEnd(r.startContainer,r.startOffset);b.setStart(r.endContainer,r.endOffset);return [plain(a.toString()),plain(b.toString())]};

// Random content of `#h`: every letter is another one, and every object and
// every island has its own number in `data-i`.
window.content = function (rnd) {
  const pick = (a) => a[rnd(a.length)];
  const many = (n, f) => Array.from({ length: rnd(n) + 1 }, f).join('');
  let letter = 0;
  let object = 0;
  const word = () => many(2, () => String.fromCharCode(0x4e00 + letter++));
  const text = () =>
    pick(['', '', ' ', '\n']) + many(3, () => word() + pick(['', '', ' ', '\n', '\n\n', ' \n ']));
  const space = (values) => `style="white-space: ${pick(values)}"`;
  const island = (tag, inner) =>
    `<${tag} contenteditable="false" data-i="${object++}">${inner}</${tag}>`;
  const inline = (d) => {
    switch (rnd(d > 2 ? 7 : 13)) {
      case 0: return '<br>';
      case 1: case 2: case 3: return text();
      case 4: return `<img data-i="${object++}">`;
      case 5: return `<input data-i="${object++}">`;
      case 6: return pick(['<!--c-->', '<b></b>', '<span style="display: none">-</span>']);
      case 7: case 8: return `<b>${inlines(d + 1)}</b>`;
      case 9: return `<i ${space(['normal', 'pre-wrap'])}>${inlines(d + 1)}</i>`;
      case 10: return `<a href="x">${inlines(d + 1)}</a>`;
      case 11: return `<b>${inlines(d + 1)}${block(d + 1)}</b>`;
      default: return island('span', '-');
    }
  };
  const inlines = (d) => many(3, () => inline(d));
  const block = (d) => {
    switch (rnd(d > 2 ? 6 : 13)) {
      case 0: return `<p>${inlines(1)}</p>`;
      case 1: return `<pre>${inlines(1)}</pre>`;
      case 2: return `<div ${space(['pre-wrap', 'pre-line', 'normal'])}>${inlines(1)}</div>`;
      case 3: return inlines(1);
      case 4: return island('div', pick(['-', '-<div contenteditable="true">-</div>']));
      case 5: return pick(['<hr>', '\n', ' ', '<p><br></p>', '<p></p>', '<p><b></b></p>', '<div></div>']);
      case 6: return `<ul><li>${inlines(1)}</li><li>${blocks(d + 1)}</li></ul>`;
      case 7: return `<div>${blocks(d + 1)}</div>`;
      case 8:
        return `<table><tbody><tr><td>${inlines(1)}</td><td>${blocks(d + 1)}</td></tr></tbody></table>`;
      case 9: return `<ol><li>${inlines(1)}<ul><li>${inlines(1)}</li></ul></li></ol>`;
      case 10: return `<h2>${inlines(1)}</h2>`;
      default: return `<blockquote>${blocks(d + 1)}</blockquote>`;
    }
  };
  const blocks = (d) => many(4, () => block(d));
  return blocks(0);
};

// The letters and the objects in `root`: the name, the point before it, the
// number of its line. A block that is not editable is in braces.
window.units = function (root) {
  const found = [];
  let line = 0;
  const visit = (n) => {
    if (n.nodeType === 3) {
      const breaks = n.data.includes('\n') && getComputedStyle(n.parentNode).whiteSpace !== 'normal';
      [...n.data].forEach((c, i) => {
        if (plain(c)) found.push([c, n, i, line]);
        else if (breaks && c === '\n') line += 1;
      });
      return;
    }
    if (n.nodeType !== 1 || n.style.display === 'none') return;
    const block = !['a', 'b', 'i', 'span', 'img', 'input'].includes(n.localName);
    if (block) line += 1;
    if (n.dataset.i) {
      const name = block ? `{${n.dataset.i}}` : `<${n.dataset.i}>`;
      found.push([name, n.parentNode, [...n.parentNode.childNodes].indexOf(n), line]);
    } else {
      n.childNodes.forEach(visit);
    }
    if (block) line += 1;
  };
  root.childNodes.forEach(visit);
  return found;
};

// Runs a command on random content with a random selection, then types a
// letter: only the selected content goes, the letter is in its place, undo
// gives the first markup and redo the last. Returns what is wrong.
window.fuzz = function (seed) {
  let x = (seed * 2654435761) >>> 0 || 1;
  const rnd = (n) => {
    x = (x ^ (x << 13)) >>> 0;
    x ^= x >>> 17;
    x = (x ^ (x << 5)) >>> 0;
    return x % n;
  };
  const pick = (a) => a[rnd(a.length)];
  const root = document.getElementById('h');
  root.innerHTML = content(rnd);
  root.focus();
  const places = [root];
  const visit = (n) => {
    if (n.nodeType !== 1 && n.nodeType !== 3) return;
    if (n.nodeType === 1 && n.matches('[data-i], br, hr, [style*=none]')) return;
    places.push(n);
    n.childNodes.forEach(visit);
  };
  root.childNodes.forEach(visit);
  const end = () => {
    const n = pick(places);
    return [n, rnd((n.data ?? n.childNodes).length + 1)];
  };
  getSelection().setBaseAndExtent(...end(), ...end());
  if (getSelection().isCollapsed) return '';
  const range = getSelection().getRangeAt(0);
  const parts = [[], [], []];
  const first = units(root);
  for (const [unit, n, i] of first) {
    const after = range.comparePoint(n, i) >= 0 && range.comparePoint(n, i + 1) > 0;
    parts[range.comparePoint(n, i) < 0 ? 0 : after ? 2 : 1].push(unit);
  }
  const [head, selected, tail] = parts;
  const [before, marked] = [root.innerHTML, show()];
  // A selection of collapsed white space is a caret (as in Chromium): a
  // deletion there takes what is next to it.
  const deletions = selected.length ? [['delete', ''], ['forwardDelete', '']] : [];
  const [command, value] = pick(
    [...deletions, ['insertText', 'X'], ['insertParagraph', ''], ['insertLineBreak', '']]);
  document.execCommand(command, false, value);
  const [second, after] = [units(root), show()];
  const deleted = second.map((u) => u[0]);
  const fail = [];
  const check = (what, got, want) => {
    if (got.join('') === want.join('')) return;
    const kind = !want.every((u) => got.includes(u)) ? 'lost' : got.length > want.length ? 'left' : 'moved';
    fail.push(`${what} ${kind}: ${got.join('')} for ${want.join('')}`);
  };
  check('deleting', deleted.filter((u) => u !== 'X'), [...head, ...tail]);
  // No other line break goes. (New ones are possible: white space of a `<p>`
  // that joins a `<pre>`, as in Chromium.)
  const lines = new Map(second.map((u) => [u[0], u[3]]));
  first.slice(1).forEach(([unit, , , line], i) => {
    const [previous, , , above] = first[i];
    if (i + 1 === head.length || line === above || !lines.has(unit)) return;
    if (lines.get(unit) === lines.get(previous)) fail.push(`joined: ${previous} and ${unit}`);
  });
  if (!root.contains(getSelection().anchorNode)) fail.push('the caret is not in the host');
  document.execCommand('insertText', false, 'Z');
  // The caret can be at the other side of a block that is not editable.
  const visible = (u) => u[0] !== '{';
  const typed = units(root).map((u) => u[0]).filter(visible);
  check('typing', typed, [...head, ...value, 'Z', ...tail].filter(visible));
  const last = root.innerHTML;
  let steps = 0;
  while (steps < 3 && root.innerHTML !== before) {
    document.execCommand('undo');
    steps += 1;
  }
  if (root.innerHTML !== before) fail.push('undo: ' + show());
  for (; steps > 0; steps -= 1) document.execCommand('redo');
  if (root.innerHTML !== last) fail.push('redo: ' + show());
  return fail.length ? [seed + ' ' + command, marked, after, ...fail].join('\n  ') : '';
};
