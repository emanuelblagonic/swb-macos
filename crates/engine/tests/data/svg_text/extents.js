// The boxes of characters, rotation with baselines. The helpers are in page.html.
(() => {
  const ext = (name, markup) => {
    s.innerHTML = markup; const e = s.querySelector('text'), a = [];
    for (let i = 0; i < e.getNumberOfChars(); i++) a.push(t(() => b(e.getExtentOfChar(i))) + (e.getRotationOfChar(i) ? '@' + r(e.getRotationOfChar(i)) : ''));
    out.push(name + ' = ' + b(e.getBBox()) + ' | ' + a.join(' '));
  };
  const f = 'font-family:DejaVu Sans';
  const cases = {
    'plain': '<text x=10 y=50>abc</text>',
    'hebrew': '<text x=10 y=50>\u05e9\u05dc\u05d5\u05dd</text>',
    'hebrew dx': '<text x=10 y=50 dx="0 5 5 5">\u05e9\u05dc\u05d5\u05dd</text>',
    'rotate': '<text x=10 y=50 rotate="0 30 90 180 -45">abcde</text>',
    'rotate middle': '<text x=10 y=50 rotate="0 30 90" dominant-baseline=middle>abcde</text>',
    'rotate shift': '<text x=10 y=50>a<tspan rotate="0 30 90" baseline-shift=5>bcd</tspan>e</text>',
    'rotate length': '<text x=10 y=50 rotate=30 textLength=100 lengthAdjust=spacingAndGlyphs>abc</text>',
    'rotate anchor': '<text x=100 y=50 rotate=90 text-anchor=middle>abc</text>',
    'lig': `<text x=10 y=50 style="${f}">fix</text>`,
    'lig rotate': `<text x=10 y=50 rotate=30 style="${f}">fix</text>`,
    'mark': '<text x=10 y=50 rotate=30>ae\u0301o</text>',
    'path': '<path id=p d="M10 100 Q60 20 110 100"/><text><textPath href="#p">abcdef</textPath></text>',
    'path middle': '<path id=p d="M10 100 Q60 20 110 100"/><text dominant-baseline=middle><textPath href="#p">abcdef</textPath></text>',
    'path rotate': '<path id=p d="M10 100 H110"/><text rotate=30><textPath href="#p">abc</textPath></text>',
    'path glyphs': '<path id=p d="M10 100 Q60 20 110 100"/><text><textPath href="#p" textLength=100 lengthAdjust=spacingAndGlyphs>abc</textPath></text>',
    'path hidden': '<path id=p d="M10 100 H30"/><text><textPath href="#p">abc</textPath></text>',
    'size 11.5': '<text x=10 y=50 font-size=11.5>abc</text>',
    'sizes': '<text x=10 y=50>a<tspan font-size=10>b</tspan>c</text>',
    'sizes middle': '<text x=10 y=50 dominant-baseline=middle>a<tspan font-size=10>b</tspan>c</text>',
  };
  for (const [k, v] of Object.entries(cases)) ext(k, v);
  return out.join('\n');
})()
