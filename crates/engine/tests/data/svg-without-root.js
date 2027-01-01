// transform-origin in foreignObject; SVG elements outside an svg; clip paths and hits
(() => {
  const out = [], P = document.getElementById('p') || document.body;
  const put = (name, html, f) => { P.innerHTML = html; let r; try { r = f(P) } catch (e) { r = String(e) } out.push(name + ' = ' + r); P.innerHTML = '' };
  const R = (e) => { const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height].map((v) => +v.toFixed(2)).join(' ') };
  const S = 'http://www.w3.org/2000/svg';
  const fo = (inner, attrs = '') => `<svg width=200 height=150><foreignObject id=f x=10 y=20 width=100 height=80 ${attrs}>${inner}</foreignObject></svg>`;
  const origin = (q) => (p) => getComputedStyle(p.querySelector(q)).transformOrigin + ' | ' + R(p.querySelector(q));
  put('origin div', fo('<div id=d style="width:30px;height:20px;transform:rotate(90deg)"></div>'), origin('#d'));
  put('origin nested div', fo('<div><div id=d style="width:30px;height:20px;transform:rotate(90deg)"></div></div>'), origin('#d'));
  put('origin span', fo('<span id=d style="display:inline-block;width:30px;height:20px;transform:rotate(90deg)"></span>'), origin('#d'));
  put('origin svg', fo('<svg id=d style="width:30px;height:20px;transform:rotate(90deg)"></svg>'), origin('#d'));
  put('origin svg in div', fo('<div><svg id=d style="width:30px;height:20px;transform:rotate(90deg)"></svg></div>'), origin('#d'));
  put('origin rect in it', fo('<svg><rect id=d style="width:30px;height:20px;transform:rotate(90deg)"></rect></svg>'), origin('#d'));
  put('origin fo', fo('', 'style="transform:rotate(90deg)"'), origin('#f'));
  put('origin plain svg', '<svg id=d style="width:30px;height:20px;transform:rotate(90deg)"></svg>', origin('#d'));
  for (const name of ['rect', 'g', 'a', 'text', 'foreignObject', 'svg', 'circle', 'switch', 'title', 'style', 'foo', 'use', 'image', 'symbol', 'defs'])
    put('alone ' + name, '<div id=d style="width:200px">x</div>', (p) => {
      const e = document.createElementNS(S, name);
      e.append('some text');
      const b = document.createElement('b'); b.textContent = 'bold'; e.append(b);
      p.firstChild.append(e);
      return [getComputedStyle(e).display, e.getClientRects().length, b.getClientRects().length, R(b), p.firstChild.innerText, p.firstChild.scrollHeight].join(' | ');
    });
  put('alone rect in fo', fo('<div id=d>x</div>'), (p) => {
    const e = document.createElementNS(S, 'rect'); e.append('text'); p.querySelector('#f').append(e);
    return [getComputedStyle(e).display, e.getClientRects().length].join(' | ');
  });
  const hit = (...at) => (p) => { const r = p.querySelector('svg').getBoundingClientRect(); return at.map(([x, y]) => { const e = document.elementFromPoint(r.x + x, r.y + y); return e && (e.id || e.localName) }).join(' ') };
  const D = '<div id=d style="width:60px;height:40px;background:red"></div>';
  put('clip circle', fo(D, 'style="clip-path:circle(10px at 50px 40px)"'), hit([15, 25], [60, 60], [100, 90]));
  put('clip circle 2', fo(D, 'style="clip-path:circle(10px at 30px 20px)"'), hit([15, 25], [40, 40], [100, 90]));
  put('clip inset', fo(D, 'style="clip-path:inset(20px)"'), hit([15, 25], [40, 45], [100, 90]));
  put('clip url', '<svg width=200 height=150><clipPath id=c><circle cx=40 cy=40 r=10 /></clipPath><foreignObject id=f x=10 y=20 width=100 height=80 clip-path="url(#c)">' + D + '</foreignObject></svg>', hit([15, 25], [40, 40], [100, 90]));
  put('clip url rect', '<svg width=200 height=150><clipPath id=c><rect x=30 y=30 width=20 height=20 /></clipPath><foreignObject id=f x=10 y=20 width=100 height=80 clip-path="url(#c)">' + D + '</foreignObject></svg>', hit([15, 25], [40, 40], [100, 90]));
  put('clip on g', '<svg width=200 height=150><clipPath id=c><circle cx=40 cy=40 r=10 /></clipPath><g clip-path="url(#c)"><foreignObject id=f x=10 y=20 width=100 height=80>' + D + '</foreignObject></g></svg>', hit([15, 25], [40, 40], [100, 90]));
  put('clip in div', fo('<div style="width:60px;height:40px;clip-path:circle(10px at 30px 20px)">' + D + '</div>'), hit([15, 25], [40, 40], [100, 90]));
  put('opacity 0', fo(D, 'style="opacity:0"'), hit([15, 25]));
  put('mask', '<svg width=200 height=150><mask id=c><circle cx=40 cy=40 r=10 fill=#fff /></mask><foreignObject id=f x=10 y=20 width=100 height=80 mask="url(#c)">' + D + '</foreignObject></svg>', hit([15, 25], [40, 40], [100, 90]));
  put('rounded', fo(D, 'style="border-radius:40px"'), hit([12, 22], [40, 40]));
  put('outside visible', fo('<div id=d style="width:160px;height:20px;background:red"></div>', 'style="overflow:visible"'), hit([150, 25], [150, 60]));
  put('outside clipped', fo('<div id=d style="width:160px;height:20px;background:red"></div>'), hit([150, 25], [150, 60]));
  put('scroll area', '<div id=s style="width:100px;height:100px;overflow:auto">' + fo('<div id=d style="width:360px;height:220px;background:red"></div>', 'style="overflow:visible"').replace('<svg', '<svg style="overflow:visible;display:block"') + '</div>', (p) => p.firstChild.scrollWidth + ' ' + p.firstChild.scrollHeight);
  put('scroll area clipped svg', '<div id=s style="width:100px;height:100px;overflow:auto">' + fo('<div id=d style="width:360px;height:220px;background:red"></div>', 'style="overflow:visible"').replace('<svg', '<svg style="display:block"') + '</div>', (p) => p.firstChild.scrollWidth + ' ' + p.firstChild.scrollHeight);
  put('scroll area moved fo', '<div id=s style="width:100px;height:100px;overflow:auto"><svg width=50 height=50 style="overflow:visible;display:block"><foreignObject x=300 y=200 width=50 height=40></foreignObject></svg></div>', (p) => p.firstChild.scrollWidth + ' ' + p.firstChild.scrollHeight);
  put('scroll area moved rect', '<div id=s style="width:100px;height:100px;overflow:auto"><svg width=50 height=50 style="overflow:visible;display:block"><rect x=300 y=200 width=50 height=40></rect></svg></div>', (p) => p.firstChild.scrollWidth + ' ' + p.firstChild.scrollHeight);
  return out.join('\n');
})()
