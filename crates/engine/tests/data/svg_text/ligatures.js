// Ligatures, white space around paths, computed baselines. The helpers are in page.html.
(() => {
  const f = 'font-family:DejaVu Sans', cases = {
    'lig': `<text x=10 y=50 style="${f}">fix</text>`,
    'lig rotate': `<text x=10 y=50 rotate=10 style="${f}">fix</text>`,
    'lig rotate one': `<text x=10 y=50 rotate="0 10" style="${f}">fix</text>`,
    'lig x': `<text x="10 40" y=50 style="${f}">fix</text>`,
    'lig dx': `<text x=10 dx="0 5" y=50 style="${f}">fix</text>`,
    'lig length': `<text x=10 y=50 textLength=100 style="${f}">fix</text>`,
    'lig glyphs': `<text x=10 y=50 textLength=100 lengthAdjust=spacingAndGlyphs style="${f}">fix</text>`,
    'lig path': `<path id=p d="M10 100 H210"/><text style="${f}"><textPath href="#p">fix</textPath></text>`,
    'lig span': `<text x=10 y=50 style="${f}">f<tspan>i</tspan>x</text>`,
    'lig spacing': `<text x=10 y=50 style="${f};letter-spacing:1px">fix</text>`,
    'lig ffi': `<text x=10 y=50 style="${f}">affine</text>`,
    'lig ffi dx': `<text x=10 y=50 dx="0 0 0 3" style="${f}">affine</text>`,
    'mark dx': `<text x=10 y=50 dx="0 0 3 4">ae\u0301o</text>`,
    'mark spacing': `<text x=10 y=50 style="letter-spacing:5px">ae\u0301o</text>`,
    'kern y': `<text x=10 y=50>AV<tspan y=50>AV</tspan>AV</text>`,
    'kern rotate': `<text x=10 y=50 rotate="0 0 0">AVAVAV</text>`,
    'kern rotate one': `<text x=10 y=50 rotate="0 0 1">AVAVAV</text>`,
    'kern length': `<text x=10 y=50 textLength=100>AVAVAV</text>`,
    'space before path': `<path id=p d="M10 100 H210"/><text>ab <textPath href="#p">cd</textPath> ef</text>`,
    'space in path': `<path id=p d="M10 100 H210"/><text>ab<textPath href="#p"> cd </textPath>ef</text>`,
    'case spans': `<text x=10 y=50 style="text-transform:capitalize">ab<tspan>cd</tspan> ef</text>`,
    'br': `<text x=10 y=50 style="white-space:pre">a\nb\tc</text>`,
    'pre-line': `<text x=10 y=50 style="white-space:pre-line">a\n b  c</text>`,
    'break-spaces': `<text x=10 y=50 style="white-space:break-spaces">a  b </text>`,
    'nbsp': `<text x=10 y=50>\u00a0a\u00a0\u00a0b\u00a0</text>`,
    'xml default': `<text x=10 y=50 style="white-space:pre" xml:space=default>a  b</text>`,
    'xml preserve normal': `<text x=10 y=50 style="white-space:normal" xml:space=preserve>a  b</text>`,
    'word-spacing nbsp': `<text x=10 y=50 style="word-spacing:10px">a\u00a0b c</text>`,
    'hidden chars': `<text x=10 y=50 style="display:none">abc</text>`,
    'length shift': `<text x=10 y=50 textLength=100>a<tspan baseline-shift=5 dx=10>b</tspan>c</text>`,
    'nested length zero': `<text x=10 y=50 textLength=100>a<tspan textLength=0>bc</tspan>d</text>`,
  };
  run(cases);
  s.innerHTML = '<text id=t x=10 y=50>a<tspan id=u>b</tspan></text>';
  const T = document.getElementById('t'), U = document.getElementById('u');
  for (const p of ['baseline-shift', 'alignment-baseline', 'dominant-baseline', 'baseline-source', 'glyph-orientation-vertical', 'text-orientation', 'writing-mode', 'vertical-align'])
    for (const v of ['', 'sub', 'super', 'baseline', '5', '5px', '10%', '-1em', 'calc(1px + 10%)', 'auto', 'middle', 'top', 'before-edge', 'text-before-edge', 'hanging', 'text-top', 'center', 'foo', 'inherit', 'tb', 'vertical-rl', 'mixed', '90']) {
      T.removeAttribute('style'); T.style.setProperty(p, v); const a = getComputedStyle(T).getPropertyValue(p), c = getComputedStyle(U).getPropertyValue(p), raw = T.style.cssText;
      T.removeAttribute('style'); T.setAttribute(p, v); const d = getComputedStyle(T).getPropertyValue(p); T.removeAttribute(p);
      out.push(`${p} ${v || '-'} = ${a} | ${c} | ${raw} | ${d}`);
    }
  // The text of HTML.
  const line = document.body.appendChild(document.createElement('p'));
  for (const style of ['', 'letter-spacing:1px', 'letter-spacing:1px;font-variant-ligatures:common-ligatures', "letter-spacing:1px;font-feature-settings:'liga' 1", 'word-spacing:1px', 'font-variant-ligatures:none', 'letter-spacing:.001px']) {
    line.innerHTML = `<span style="font:20px DejaVu Sans;${style}">fi</span>`;
    out.push(`html fi ${style || '-'} = ${r(line.firstChild.getBoundingClientRect().width)}`);
  }
  return out.join('\n');
})()
