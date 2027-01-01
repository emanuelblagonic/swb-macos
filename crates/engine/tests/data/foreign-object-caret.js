// moving the selection in a foreignObject
(() => {
  const out = [], host = document.createElement('div'), S = getSelection();
  document.body.append(host);
  const at = () => `${S.anchorNode && (S.anchorNode.nodeValue || S.anchorNode.id || S.anchorNode.nodeName)}:${S.anchorOffset}-${S.focusNode && (S.focusNode.nodeValue || S.focusNode.id || S.focusNode.nodeName)}:${S.focusOffset}`;
  for (const [n, open, close] of [['html', '<div>', '</div>'], ['fo', '<svg width=300 height=150><foreignObject x=10 y=30 width=200 height=100>', '</foreignObject></svg>'], ['text', '<svg width=300 height=150><text x=5 y=20 id=t>svg text</text><foreignObject x=10 y=30 width=200 height=100>', '</foreignObject></svg>']]) {
    host.innerHTML = `<p id=p>before</p>${open}<div id=d>one <b>two</b> three</div><div id=e>next line</div>${close}<p id=q>after</p>`;
    const d = document.getElementById('d'), t = d.lastChild, q = [];
    for (const [alter, dir, g] of [['move', 'forward', 'character'], ['move', 'backward', 'character'], ['move', 'forward', 'word'], ['move', 'backward', 'word'], ['move', 'forward', 'line'], ['move', 'backward', 'line'], ['move', 'forward', 'lineboundary'], ['extend', 'backward', 'word']]) {
      S.collapse(t, 3); S.modify(alter, dir, g); q.push(at());
    }
    S.selectAllChildren(d); S.modify('extend', 'backward', 'word'); q.push(at());
    S.collapse(d, 3); S.modify('move', 'backward', 'word'); q.push(at());
    S.collapse(d.firstChild, 0); S.modify('move', 'backward', 'character'); q.push(at());
    S.collapse(document.getElementById('e').firstChild, 9); S.modify('move', 'forward', 'character'); q.push(at());
    q.forEach((x, i) => out.push(`${n} ${i} = ${x}`));
  }
  host.remove();
  return out.join('\n');
})()
