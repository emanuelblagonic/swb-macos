// Baselines of an element in elements. The helpers are in page.html.
(() => {
  const cases = {}, B = ['auto', 'alphabetic', 'middle', 'hanging'];
  for (const a of B) for (const b of ['', ...B]) for (const c of ['', 'auto', 'hanging'])
    cases[`parent ${a || '-'} own ${b || '-'} align ${c || '-'}`] = `<text x=10 y=50 ${a && 'dominant-baseline=' + a}>a<tspan ${b && 'dominant-baseline=' + b} ${c && 'alignment-baseline=' + c}>b</tspan></text>`;
  for (const a of ['middle', 'hanging']) for (const b of ['auto', 'middle', 'hanging'])
    cases[`three ${a} ${b}`] = `<text x=10 y=50 dominant-baseline=${a}>a<tspan dominant-baseline=${b}>b<tspan dominant-baseline=auto>c</tspan></tspan></text>`;
  Object.assign(cases, {
    'g parent': '<g dominant-baseline=hanging><text x=10 y=50 dominant-baseline=auto>a</text></g>',
    'g parent middle': '<g dominant-baseline=hanging><text x=10 y=50 dominant-baseline=middle>a</text></g>',
    'start left dx': '<text x=100 y=50 dx="0 -50">ab</text>',
    'end left dx': '<text x=100 y=50 dx="0 -50" text-anchor=end>ab</text>',
    'rtl left dx': '<text x=100 y=50 dx="0 -50" direction=rtl>ab</text>',
    'start left length': '<text x=100 y=50 textLength=5>abc</text>',
    'sizes in big': '<text x=10 y=50 dominant-baseline=middle style="font-size:40px">a<tspan dominant-baseline=auto style="font-size:20px">b</tspan></text>',
    'kern sizes': '<text x=10 y=50>AV<tspan style="font-size:21px">AV</tspan>AV</text>',
    'kern weights': '<text x=10 y=50>AV<tspan style="font-weight:bold">AV</tspan>AV</text>',
    'kern color': '<text x=10 y=50>AV<tspan style="color:red">AV</tspan>AV</text>',
    'kern dx span': '<text x=10 y=50>AV<tspan dx=0>AV</tspan>AV</text>',
    'kern x span': '<text x=10 y=50>AV<tspan x=40>AV</tspan>AV</text>',
    'kern shift': '<text x=10 y=50>AV<tspan baseline-shift=5>AV</tspan>AV</text>',
    'kern anchor': '<text x=10 y=50>AV<tspan text-anchor=middle>AV</tspan>AV</text>',
    'kern letter-spacing': '<text x=10 y=50>AV<tspan style="letter-spacing:1px">AV</tspan>AV</text>',
    'kern letter-spacing all': '<text x=10 y=50 style="letter-spacing:1px">AVAVAV</text>',
    'kern space': '<text x=10 y=50>A <tspan> V</tspan></text>',
    'path kern': '<path id=p d="M10 100 H210"/><text>A<textPath href="#p">VAV</textPath>A</text>',
    'viewbox': '<svg viewBox="0 0 80 60" width=800 height=600><text x=1 y=5 style="font-size:1.45px">Hxg<tspan dominant-baseline=middle>x</tspan></text></svg>',
    'viewbox stretched': '<svg viewBox="0 0 80 600" width=800 height=600 preserveAspectRatio=none><text x=1 y=50 style="font-size:1.45px">Hxg<tspan dominant-baseline=middle>x</tspan></text></svg>',
    'size 14.5': '<text x=10 y=50 style="font-size:14.5px">Hxg<tspan dominant-baseline=central>x</tspan></text>',
    'size 14.5 serif': '<text x=10 y=50 style="font:14.5px Liberation Serif">Hxg<tspan dominant-baseline=central>x</tspan></text>',
  });
  run(cases);
  return out.join('\n');
})()
