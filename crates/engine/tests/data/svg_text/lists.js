// The characters of SVG texts: counts, lengths, places, extents and boxes. The helpers are in page.html.
(() => {
  const cases = {
    plain: '<text x=10 y=30>Hello</text>',
    anchor: '<text x=100 y=30 text-anchor=middle>Hello</text>',
    end: '<text x=100 y=30 text-anchor=end>Hello</text>',
    lists: '<text x="10 30 60" y="30 35" dx="1 2" dy="0 3 4">Hello</text>',
    rotate: '<text x=10 y=30 rotate="10 20 30">Hello</text>',
    'rotate one': '<text x=10 y=30 rotate=45>Hello</text>',
    'rotate tspan': '<text x=10 y=30 rotate="10 20 30">He<tspan rotate="40 50">ll</tspan>o W</text>',
    'rotate tspan none': '<text x=10 y=30 rotate="10 20 30">He<tspan>ll</tspan>o W</text>',
    'length spacing': '<text x=10 y=30 textLength=100>Hello</text>',
    'length glyphs': '<text x=10 y=30 textLength=100 lengthAdjust=spacingAndGlyphs>Hello</text>',
    'length shorter': '<text x=10 y=30 textLength=30>Hello</text>',
    'length shorter glyphs': '<text x=10 y=30 textLength=30 lengthAdjust=spacingAndGlyphs>Hello</text>',
    'length percent': '<text x=10 y=30 textLength=25%>Hello</text>',
    'length zero': '<text x=10 y=30 textLength=0>Hello</text>',
    'length negative': '<text x=10 y=30 textLength=-5>Hello</text>',
    'length em': '<text x=10 y=30 textLength=5em>Hello</text>',
    'length middle': '<text x=200 y=30 textLength=100 text-anchor=middle>Hello</text>',
    'length end': '<text x=200 y=30 textLength=100 text-anchor=end>Hello</text>',
    'length tspan': '<text x=10 y=30>ab<tspan textLength=80>cde</tspan>fg</text>',
    'length both': '<text x=10 y=30 textLength=200>ab<tspan textLength=80>cde</tspan>fg</text>',
    'length both glyphs': '<text x=10 y=30 textLength=200 lengthAdjust=spacingAndGlyphs>ab<tspan textLength=80>cde</tspan>fg</text>',
    'length with x': '<text x="10 60 90" y=30 textLength=200>Hello</text>',
    'length with dx': '<text x=10 dx="0 5 5" y=30 textLength=200>Hello</text>',
    'length over lines': '<text x=10 y=30 textLength=200>He<tspan x=10 dy=20>llo</tspan></text>',
    'length one char': '<text x=10 y=30 textLength=200>H</text>',
    'length one char glyphs': '<text x=10 y=30 textLength=200 lengthAdjust=spacingAndGlyphs>H</text>',
    'length scaled': '<text x=100 y=300 transform="scale(.1)" textLength=1000 font-size=200 style="font-size:200px">Hello</text>',
    'length letter-spacing': '<text x=10 y=30 textLength=150 style="letter-spacing:5px">Hello</text>',
    'letter-spacing': '<text x=10 y=30 style="letter-spacing:5px">Hello</text>',
    'word-spacing': '<text x=10 y=30 style="word-spacing:10px">a b c</text>',
    spaces: '<text x=10 y=30>  a   b  </text>',
    'spaces kept': '<text x=10 y=30 xml:space=preserve>  a   b  </text>',
    'spaces pre': '<text x=10 y=30 style="white-space:pre">  a   b  </text>',
    'spaces in tspans': '<text x=10 y=30> a <tspan> b </tspan> c </text>',
    empty: '<text x=10 y=30></text>',
    'only space': '<text x=10 y=30>   </text>',
    'line break': '<text x=10 y=30>a\n  b</text>',
    ligature: '<text x=10 y=30>affine</text>',
    combining: '<text x=10 y=30>ae\u0301o</text>',
    'combining with x': '<text x="10 20 40 60" y=30>ae\u0301o</text>',
    kerning: '<text x=10 y=30>AVAVA To</text>',
    'kerning across': '<text x=10 y=30>A<tspan>V</tspan>A</text>',
    'kerning dx': '<text x=10 y=30 dx="0 0 0 0 0">AVAVA</text>',
    'nested lists': '<text x="10 20 30 40 50 60" y=30>ab<tspan x="100 110">cd</tspan>ef</text>',
    'nested dx': '<text x=10 y=30 dx="1 2 3 4 5 6">ab<tspan dx="10 20">cdx</tspan>ef</text>',
    'tspan y': '<text x=10 y=30>ab<tspan y=50>cd</tspan>ef</text>',
    'tspan dy': '<text x=10 y=30>ab<tspan dy=-8 style="font-size:12px">cd</tspan>ef</text>',
    'font sizes': '<text x=10 y=30>ab<tspan style="font-size:40px">cd</tspan>ef</text>',
    'display none': '<text x=10 y=30>ab<tspan style="display:none">cd</tspan>ef</text>',
    hidden: '<text x=10 y=30>ab<tspan style="visibility:hidden">cd</tspan>ef</text>',
    'anchor tspans': '<text x=100 y=30 text-anchor=middle>ab<tspan x=200>cd</tspan>ef</text>',
    'anchor in tspan': '<text x=100 y=30>ab<tspan x=200 text-anchor=end>cd</tspan>ef</text>',
    'anchor dx': '<text x=100 y=30 dx="5 5" text-anchor=middle>abcd</text>',
    'percent x': '<text x=50% y=10%>ab</text>',
    'em x': '<text x=2em y=2em dy=.35em>ab</text>',
    'small font': '<text x=10 y=30 style="font-size:1px">Hello</text>',
    'small font scaled': '<text x=1 y=3 transform="scale(10)" style="font-size:2px">Hello</text>',
    'text-rendering': '<text x=10 y=30 text-rendering=geometricPrecision>Hello AVA</text>',
  };
  for (const [name, markup] of Object.entries(cases)) {
    s.innerHTML = markup;
    all(name, s.firstChild);
    const inner = s.firstChild.querySelectorAll('tspan');
    inner.forEach((e, i) => all(name + ' / tspan ' + i, e));
  }
  // Ranges and errors.
  s.innerHTML = '<text id=t x=10 y=30>Hello <tspan id=u>big</tspan> world</text>';
  const T = document.getElementById('t'), U = document.getElementById('u');
  for (const a of [[0, 2], [0, 100], [3, 0], [20, 1], [-1, 1], [0, -1], [5, 4]]) out.push('getSubStringLength ' + a + ' = ' + t(() => r(T.getSubStringLength(...a))) + ' | ' + t(() => r(U.getSubStringLength(...a))));
  for (const i of [0, 5, 6, 14, 15, -1]) for (const m of ['getStartPositionOfChar', 'getEndPositionOfChar', 'getExtentOfChar', 'getRotationOfChar']) out.push(m + ' ' + i + ' = ' + t(() => { const v = T[m](i); return typeof v == 'number' ? r(v) : v.width === undefined ? p(v) : b(v); }) + ' | ' + t(() => { const v = U[m](i); return typeof v == 'number' ? r(v) : v.width === undefined ? p(v) : b(v); }));
  const pt = (x, y) => { const q = T.getStartPositionOfChar(0); q.x = x; q.y = y; return q; };
  for (const [x, y] of [[0, 0], [11, 25], [24, 25], [24, 10], [24, 34], [24, 36], [70, 25], [200, 25]]) out.push('getCharNumAtPosition ' + x + ' ' + y + ' = ' + t(() => T.getCharNumAtPosition(pt(x, y))) + ' | ' + t(() => U.getCharNumAtPosition(pt(x, y))) + ' | ' + t(() => T.getCharNumAtPosition({ x, y })));
  out.push('constants = ' + [T.LENGTHADJUST_UNKNOWN, T.LENGTHADJUST_SPACING, T.LENGTHADJUST_SPACINGANDGLYPHS, SVGTextPathElement.TEXTPATH_METHODTYPE_ALIGN]);
  out.push('types = ' + [T.getStartPositionOfChar(0), T.getExtentOfChar(0)].map(v => Object.prototype.toString.call(v)).join(' '));
  const d = document.createElementNS('http://www.w3.org/2000/svg', 'text'); d.textContent = 'abc';
  out.push('detached = ' + d.getNumberOfChars() + ' ' + d.getComputedTextLength() + ' ' + t(() => p(d.getStartPositionOfChar(0))) + ' ' + b(d.getBBox()));
  s.innerHTML = '<defs><text id=t x=10 y=30>abc</text></defs>';
  const D = document.getElementById('t');
  out.push('in defs = ' + D.getNumberOfChars() + ' ' + r(D.getComputedTextLength()) + ' ' + t(() => p(D.getStartPositionOfChar(1))) + ' ' + b(D.getBBox()));
  return out.join('\n');
})()
