// Baselines, directions and decorations of SVG texts. The helpers are in page.html.
(() => {
  const cases = {};
  for (const v of ['auto', 'alphabetic', 'middle', 'central', 'hanging', 'mathematical', 'text-top', 'text-bottom', 'text-before-edge', 'text-after-edge', 'ideographic']) {
    cases['dominant ' + v] = `<text x=10 y=50 dominant-baseline=${v}>Hxg</text>`;
    cases['dominant tspan ' + v] = `<text x=10 y=50>a<tspan dominant-baseline=${v}>Hxg</tspan>b</text>`;
    cases['dominant sizes ' + v] = `<text x=10 y=50 dominant-baseline=${v}>a<tspan style="font-size:40px">Hxg</tspan>b</text>`;
  }
  for (const v of ['auto', 'baseline', 'before-edge', 'text-before-edge', 'middle', 'central', 'after-edge', 'text-after-edge', 'ideographic', 'alphabetic', 'hanging', 'mathematical', 'top', 'center', 'bottom', 'text-top', 'text-bottom'])
    cases['alignment ' + v] = `<text x=10 y=50>a<tspan alignment-baseline=${v} style="font-size:40px">Hxg</tspan>b</text>`;
  for (const v of ['baseline', 'sub', 'super', '5', '-5px', '50%', '1em']) {
    cases['shift ' + v] = `<text x=10 y=50>a<tspan baseline-shift="${v}">Hxg</tspan>b</text>`;
    cases['shift css ' + v] = `<text x=10 y=50>a<tspan style="baseline-shift:${v}">Hxg</tspan>b</text>`;
    cases['shift nested ' + v] = `<text x=10 y=50>a<tspan baseline-shift="${v}">H<tspan baseline-shift="${v}">x</tspan>g</tspan>b</text>`;
  }
  for (const v of ['sub', 'super', 'top', 'middle', '5px']) cases['vertical-align ' + v] = `<text x=10 y=50>a<tspan style="vertical-align:${v}">Hxg</tspan>b</text>`;
  Object.assign(cases, {
    'on text shift': '<text x=10 y=50 baseline-shift=super>Hxg</text>',
    'alignment on text': '<text x=10 y=50 alignment-baseline=middle>Hxg</text>',
    'rtl direction': '<text x=200 y=50 direction=rtl>Hello</text>',
    'rtl end': '<text x=200 y=50 direction=rtl text-anchor=end>Hello</text>',
    'rtl punctuation': '<text x=200 y=50 direction=rtl>Hello, a!</text>',
    hebrew: '<text x=100 y=50>\u05d0\u05d1\u05d2</text>',
    'hebrew rtl': '<text x=100 y=50 direction=rtl>\u05d0\u05d1\u05d2</text>',
    'hebrew mixed': '<text x=100 y=50>ab \u05d0\u05d1\u05d2 cd</text>',
    'hebrew x': '<text x="100 120 140" y=50>\u05d0\u05d1\u05d2</text>',
    'bidi override': '<text x=100 y=50 style="unicode-bidi:bidi-override;direction:rtl">abc</text>',
    vertical: '<text x=100 y=50 style="writing-mode:vertical-rl">abc</text>',
    'vertical tb': '<text x=100 y=50 writing-mode=tb>abc</text>',
    'vertical upright': '<text x=100 y=50 style="writing-mode:vertical-rl;text-orientation:upright">abc</text>',
    'vertical middle': '<text x=100 y=150 writing-mode=tb text-anchor=middle>abc</text>',
    'text-indent': '<text x=10 y=50 style="text-indent:20px">abc</text>',
    'text-transform': '<text x=10 y=50 style="text-transform:uppercase">abc \u00df</text>',
    'small caps': '<text x=10 y=50 style="font-variant:small-caps">aBc</text>',
    'inline-size': '<text x=10 y=50 style="inline-size:50px">abc def ghi jkl</text>',
    'pre newline': '<text x=10 y=50 style="white-space:pre">ab\ncd</text>',
    'pre-line': '<text x=10 y=50 style="white-space:pre-line">ab\n cd</text>',
    'line-height': '<text x=10 y=50 style="line-height:60px">abc</text>',
    padding: '<text x=10 y=50><tspan style="padding:10px;margin:10px;border:5px solid">abc</tspan></text>',
    'font-size 0': '<text x=10 y=50 style="font-size:0">abc</text>',
    bold: '<text x=10 y=50 style="font-weight:bold">abc</text>',
    serif: '<text x=10 y=50 style="font-family:Liberation Serif">abc</text>',
    dejavu: '<text x=10 y=50 style="font-family:DejaVu Sans">abc</text>',
    link: '<text x=10 y=50>ab<a href="#">cd</a>ef</text>',
    'nested text': '<text x=10 y=50>ab<text x=100 y=80>cd</text>ef</text>',
    'html in text': '<text x=10 y=50>ab<title>cd</title><g><tspan>xx</tspan></g>ef</text>',
    'text in tspan in defs': '<defs><tspan id=q>zz</tspan></defs><text x=10 y=50>ab<use href="#q"/></text>',
    'zero width space': '<text x=10 y=50>a\u200bb\u00adc</text>',
    surrogates: '<text x=10 y=50 rotate="0 10 20 30">a\u{1d400}b</text>',
    'text-overflow': '<text x=10 y=50 style="text-overflow:ellipsis;overflow:hidden;width:20px">abcdef</text>',
    'transform on tspan': '<text x=10 y=50>ab<tspan transform="translate(0 30)">cd</tspan></text>',
  });
  run(cases);
  return out.join('\n');
})()
