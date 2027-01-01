// Turned characters on a line that hangs. The helpers are in page.html.
(() => {
  const P = '<path id=p d="M10 100 H210"/>', V = '<path id=p d="M100 10 V210"/>';
  run({
    'path middle': P + '<text dominant-baseline=middle><textPath href="#p">ab</textPath></text>',
    'path V middle': V + '<text dominant-baseline=middle><textPath href="#p">ab</textPath></text>',
    'path V rotate middle': V + '<text dominant-baseline=middle rotate=30><textPath href="#p">ab</textPath></text>',
    'path V rotate': V + '<text rotate=30><textPath href="#p">ab</textPath></text>',
    'path V rotate dy': V + '<text rotate=30><textPath href="#p"><tspan dy=7>ab</tspan></textPath></text>',
    'path V dy middle': V + '<text dominant-baseline=middle><textPath href="#p"><tspan dy=7>ab</tspan></textPath></text>',
    'path V super': V + '<text><textPath href="#p">a<tspan baseline-shift=super>b</tspan></textPath></text>',
    'path V rotate super': V + '<text rotate=30><textPath href="#p">a<tspan baseline-shift=super>b</tspan></textPath></text>',
    'rotate super': '<text x=10 y=50 rotate=30>a<tspan baseline-shift=super>b</tspan></text>',
    'rotate align': '<text x=10 y=50 rotate=30>a<tspan alignment-baseline=hanging>b</tspan></text>',
    'rotate align middle': '<text x=10 y=50 rotate=30 dominant-baseline=middle>a<tspan alignment-baseline=hanging>b</tspan></text>',
    'rotate auto in middle': '<text x=10 y=50 rotate=30 dominant-baseline=middle>a<tspan dominant-baseline=auto>b</tspan></text>',
    'path V align': V + '<text dominant-baseline=middle><textPath href="#p">a<tspan alignment-baseline=hanging>b</tspan></textPath></text>',
    'path V auto in middle': V + '<text dominant-baseline=middle><textPath href="#p">a<tspan dominant-baseline=auto>b</tspan></textPath></text>',
    'path end x': P + '<text dominant-baseline=middle><textPath href="#p">ab</textPath>cd</text>',
    'glyphs rotate path': P + '<text rotate=30 textLength=60 lengthAdjust=spacingAndGlyphs><textPath href="#p">ab</textPath></text>',
  });
  for (const m of [V + '<text dominant-baseline=middle><textPath href="#p">ab</textPath></text>', V + '<text rotate=30 dominant-baseline=middle><textPath href="#p">ab</textPath></text>']) {
    s.innerHTML = m; const e = s.querySelector('text');
    out.push('extents = ' + [0, 1].map(i => b(e.getExtentOfChar(i))).join(' '));
  }
  return out.join('\n');
})()
