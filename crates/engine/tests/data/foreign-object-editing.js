// an editing host around an SVG with HTML
(() => {
  const out = [], S = getSelection(), host = document.createElement('div');
  document.body.append(host);
  const nm = (n) => n && (n.nodeValue || n.id || n.nodeName);
  const at = () => `${nm(S.anchorNode)}:${S.anchorOffset}-${nm(S.focusNode)}:${S.focusOffset}`;
  const make = (inner) => {
    host.innerHTML = `<div id=h contenteditable><p id=p>before</p><svg width=300 height=100><foreignObject width=300 height=100>${inner || '<div id=d>hello big world</div>'}</foreignObject></svg><p id=q>after</p></div>`;
    document.getElementById('h').focus();
    return document.getElementById('d').firstChild;
  };
  for (const [a, d, g] of [['move', 'forward', 'character'], ['move', 'backward', 'character'], ['move', 'forward', 'word'], ['move', 'backward', 'word'], ['extend', 'forward', 'word'], ['move', 'forward', 'line'], ['move', 'forward', 'lineboundary'], ['move', 'backward', 'lineboundary']]) {
    const t = make(); S.collapse(t, 7); S.modify(a, d, g);
    out.push(`${a} ${d} ${g} = ${at()}`);
  }
  for (const [c, v] of [['insertText', 'X'], ['delete'], ['forwardDelete'], ['insertParagraph'], ['bold'], ['insertHTML', '<i>y</i>']]) {
    const t = make(); S.collapse(t, 7); if (c === 'bold') S.setBaseAndExtent(t, 6, t, 9);
    const r = document.execCommand(c, false, v);
    out.push(`${c} = ${r} | ${document.getElementById('h').innerHTML.replace(/width=.300. height=.100./g,'')} | ${at()}`);
  }
  for (const [n, o] of [['p', 6], ['q', 0]]) for (const d of ['forward', 'backward']) {
    make(); const t = document.getElementById(n).firstChild; S.collapse(t, o); S.modify('move', d, 'character'); out.push(`from ${n} ${o} ${d} = ${at()}`);
  }
  host.remove();
  return out.join('\n');
})()
