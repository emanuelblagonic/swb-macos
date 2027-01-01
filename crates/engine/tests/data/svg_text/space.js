// Xml:space. The helpers are in page.html.
(() => {
  run({
    'default in preserve': '<text x=10 y=50 xml:space=preserve>a  b<tspan xml:space=default>c  d</tspan>e  f</text>',
    'preserve in default': '<text x=10 y=50 xml:space=default>a  b<tspan xml:space=preserve>c  d</tspan>e  f</text>',
    'preserve on g': '<g xml:space=preserve><text x=10 y=50>a  b</text></g>',
    'default on g': '<g style="white-space:pre"><text x=10 y=50 xml:space=default>a  b</text></g>',
    'other value': '<g style="white-space:pre"><text x=10 y=50 xml:space=bla>a  b</text></g>',
    'upper': '<text x=10 y=50 xml:space=PRESERVE>a  b</text>',
    'attribute white-space': '<text x=10 y=50 white-space=pre>a  b</text>',
  });
  for (const [n, m] of [['preserve', '<text xml:space=preserve>a</text>'], ['default', '<text xml:space=default>a</text>'], ['default in preserve', '<g xml:space=preserve><text xml:space=default>a</text></g>'], ['inherit', '<g xml:space=preserve><text>a</text></g>'], ['rect', '<text></text><rect id=x xml:space=preserve />']]) {
    s.innerHTML = m; const e = s.querySelector('#x') || s.querySelector('text'), c = getComputedStyle(e);
    out.push('computed ' + n + ' = ' + c.whiteSpace + ' | ' + c.whiteSpaceCollapse + ' | ' + c.textWrapMode);
  }
  return out.join('\n');
})()
