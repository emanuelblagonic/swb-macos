// hits at rounded corners, clip paths of HTML boxes
(() => {
  const out = [], P = document.getElementById('p') || document.body;
  const put = (name, html, pts) => { P.innerHTML = html; const r = P.firstChild.getBoundingClientRect(); out.push(name + ' = ' + pts.map(([x, y]) => { const e = document.elementFromPoint(r.x + x, r.y + y); return e && (e.id || e.localName) }).join(' ')); P.innerHTML = '' };
  put('div', '<div id=a style="width:100px;height:80px;border-radius:40px"></div>', [[2, 2], [50, 40]]);
  put('div bg', '<div id=a style="width:100px;height:80px;border-radius:40px;background:red"></div>', [[2, 2], [50, 40]]);
  put('child', '<div id=a style="width:100px;height:80px;border-radius:40px;overflow:hidden"><div id=b style="height:80px"></div></div>', [[2, 2], [50, 40]]);
  put('svg', '<svg id=a width=100 height=80 style="border-radius:40px"><rect id=b width=100 height=80 /></svg>', [[2, 2], [50, 40]]);
  const fo = (s, c = '') => `<svg id=a width=100 height=80><foreignObject id=f width=100 height=80 style="${s}">${c}</foreignObject></svg>`;
  put('fo', fo('border-radius:40px'), [[2, 2], [50, 40]]);
  put('fo bg', fo('border-radius:40px;background:red'), [[2, 2], [50, 40]]);
  put('fo visible', fo('border-radius:40px;overflow:visible'), [[2, 2], [50, 40]]);
  put('fo child', fo('border-radius:40px', '<div id=b style="height:80px"></div>'), [[2, 2], [50, 40]]);
  put('fo child visible', fo('border-radius:40px;overflow:visible', '<div id=b style="height:80px"></div>'), [[2, 2], [50, 40]]);
  put('fo clip', fo('clip-path:inset(20px)', '<div id=b style="height:80px"></div>'), [[2, 2], [50, 40]]);
  put('fo clip wide', fo('clip-path:inset(-100px)', '<div id=b style="height:80px"></div>'), [[2, 2], [50, 40]]);
  put('fo clip url', '<svg id=a width=100 height=80><clipPath id=c><rect x=-500 y=-500 width=2000 height=2000 /></clipPath><foreignObject id=f width=100 height=80 clip-path="url(#c)"><div id=b style="height:80px"></div></foreignObject></svg>', [[2, 2], [50, 40]]);
  put('fo clip box', '<svg id=a width=100 height=80><clipPath id=c clipPathUnits=objectBoundingBox><rect width=1 height=1 /></clipPath><foreignObject id=f width=100 height=80 clip-path="url(#c)"><div id=b style="height:80px"></div></foreignObject></svg>', [[2, 2], [50, 40]]);
  put('rect clip', '<svg id=a width=100 height=80><rect id=f width=100 height=80 style="clip-path:inset(20px)"></rect></svg>', [[2, 2], [50, 40]]);
  return out.join('\n');
})()
