// Boxes of HTML in `foreignObject`.
(async () => {
  await document.fonts.load('16px L'); await document.fonts.ready;
  const out = [];
  const r = (x) => Math.round(x * 100) / 100;
  const rect = (q) => [q.x, q.y, q.width, q.height].map(r).join(' ');
  const svg = (inner, a = 'width=300 height=200') => `<svg ${a}>${inner}</svg>`;
  const fo = (inner, a = 'x=10 y=20 width=100 height=80') => `<foreignObject id=f ${a}>${inner}</foreignObject>`;
  const d = '<div id=d style="margin:5px;padding:3px;border:2px solid;height:20px;width:30px">a</div>';
  const cases = {
    plain: svg(fo(d)),
    viewbox: svg(fo(d), 'width=300 height=200 viewBox="0 0 150 100"'),
    'viewbox letterbox': svg(fo(d), 'width=300 height=200 viewBox="0 0 100 100"'),
    group: svg(`<g transform="translate(7 9) scale(2)">${fo(d)}</g>`),
    rotate: svg(`<g transform="rotate(90 50 50)">${fo(d)}</g>`),
    'own transform': svg(fo(d, 'x=10 y=20 width=100 height=80 transform="scale(.5)"')),
    'css transform': svg(fo(d, 'x=10 y=20 width=100 height=80 style="transform:scale(.5);transform-origin:center;transform-box:fill-box"')),
    'padded svg': svg(fo(d), 'width=300 height=200 style="padding:11px;border:4px solid"'),
    percent: svg(fo(d, 'x=10% y=10% width=50% height=50%')),
    'nested svg': svg(`<svg x=20 y=30 width=100 height=100 viewBox="0 0 50 50">${fo(d)}</svg>`),
    absolute: svg(fo('<div id=d style="position:absolute;right:5px;bottom:6px;width:20px;height:10px"></div>')),
    fixed: svg(fo('<div id=d style="position:fixed;right:5px;bottom:6px;width:20px;height:10px"></div>')),
    'percent child': svg(fo('<div id=d style="width:50%;height:50%"></div>')),
    flex: svg(fo('<div id=d style="width:20px;height:10px"></div>', 'x=10 y=20 width=100 height=80 style="display:flex;align-items:center;justify-content:center"')),
    inline: svg(fo('<span id=d>abc</span>')),
    'in html': `<div style="margin-left:30px;position:relative">x ${svg(fo(d))}</div>`,
    'svg inside': svg(fo('<svg id=d width=20 height=10 style="display:block"><rect id=e width=5 height=5 /></svg>')),
    'relative parent': svg(fo(`<div style="position:relative;padding:4px">${d}</div>`)),
    'no size': svg(fo(d, '')),
    'zero width': svg(fo(d, 'width=0 height=50')),
    negative: svg(fo(d, 'width=-5 height=50')),
    'css size': svg(fo(d, 'style="x:10px;y:5px;width:60px;height:40px"')),
    border: svg(fo(d, 'x=10 y=20 width=100 height=80 style="border:5px solid;padding:3px"')),
    'content-box': svg(fo(d, 'x=10 y=20 width=100 height=80 style="border:5px solid;padding:3px;box-sizing:content-box"')),
    'border-box': svg(fo(d, 'x=10 y=20 width=100 height=80 style="border:5px solid;padding:3px;box-sizing:border-box"')),
    'min width': svg(fo(d, 'x=10 y=20 width=100 height=80 style="min-width:150px;max-height:40px"')),
    margin: svg(fo(d, 'x=10 y=20 width=100 height=80 style="margin:10px"')),
    'auto size': svg(fo(d, 'x=10 y=20 style="width:auto;height:auto"')),
    hidden: svg(fo(d), 'width=300 height=200 style="display:none"'),
    'in defs': svg(`<defs>${fo(d)}</defs>`),
    'in symbol': svg(`<symbol>${fo(d)}</symbol>`),
    'in text': svg(`<text>${fo(d)}</text>`),
    'in a': svg(`<a>${fo(d)}</a>`),
    'in fo': svg(fo(svg(`<foreignObject id=f2 x=5 y=5 width=50 height=50><div id=g style="height:5px"></div></foreignObject>`, 'width=80 height=60'))),
    'html directly': svg(d),
    font: svg(`<g font-size=30 font-weight=700 color=red fill=blue letter-spacing=2>${fo('<div id=d>a</div>')}</g>`),
  };
  const host = document.createElement('div'); document.body.append(host);
  for (const [name, html] of Object.entries(cases)) {
    host.innerHTML = html;
    const v = [];
    for (const id of ['f', 'd', 'e', 'f2', 'g']) {
      const e = document.getElementById(id); if (!e) continue;
      const s = getComputedStyle(e);
      v.push(id + ':' + rect(e.getBoundingClientRect()) + ' n' + e.getClientRects().length +
        ' c' + [e.clientLeft, e.clientTop, e.clientWidth, e.clientHeight].join(',') +
        ' s' + [e.scrollWidth, e.scrollHeight].join(',') +
        ('offsetWidth' in e ? ' o' + [e.offsetLeft, e.offsetTop, e.offsetWidth, e.offsetHeight, e.offsetParent && e.offsetParent.nodeName].join(',') : '') +
        ' st' + [s.display, s.width, s.height].join(',') +
        (e.getBBox ? ' b' + rect(e.getBBox()) : ''));
    }
    out.push(name + ' = ' + v.join(' | '));
  }
  return out.join('\n');
})()
