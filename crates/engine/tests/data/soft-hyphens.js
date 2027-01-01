// Lines of a text with soft hyphens: the characters of each line and its left and right edge.
(() => {
const out = [], r = document.getElementById('r');
const lines = (p) => {
  const found = [], walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
  let node;
  while ((node = walker.nextNode())) for (let i = 0; i < node.length; i++) {
    const range = document.createRange(), ch = node.data[i];
    range.setStart(node, i);
    range.setEnd(node, i + 1);
    const box = [...range.getClientRects()].pop();
    // Collapsed white space has no place of its own.
    if (!box || (ch === ' ' && !box.width)) continue;
    let line = found.find((l) => Math.abs(l.y - box.bottom) < 6);
    if (!line) found.push((line = { y: box.bottom, text: '', left: 1e9, right: -1e9 }));
    line.text += ch === '\xad' ? '~' : ch;
    if (box.width) {
      line.left = Math.min(line.left, box.left);
      line.right = Math.max(line.right, box.right);
    }
  }
  return found.map((l) => `${l.text}[${l.left.toFixed(1)} ${l.right.toFixed(1)}]`).join(' ');
};
const add = (html, style) => {
  const p = document.createElement('p');
  p.innerHTML = html;
  p.style.cssText = style || '';
  r.append(p);
  return p;
};
const T = (name, html, style) => {
  const p = add(html, style);
  out.push(name + ' = ' + lines(p) + ' w' + p.getBoundingClientRect().width.toFixed(1));
  p.remove();
};
const H = (name, html, style) => {
  const p = add(html, style);
  out.push(name + ' = h' + p.getBoundingClientRect().height.toFixed(1));
  p.remove();
};
const S = '\xad';
for (const w of [30, 35, 36, 37, 47, 48, 49, 59, 60, 61, 72, 73, 83, 84, 85, 200]) T('fit ' + w, 'abc&shy;def', `width:${w}px`);
for (const w of [60, 72, 84, 96, 108, 120]) T('three ' + w, 'ab cd&shy;ef&shy;gh ij', `width:${w}px`);
for (const w of [60, 61, 72, 73, 84]) T('short end ' + w, 'abcd&shy;e', `width:${w}px`);
for (const w of [60, 61, 72, 73, 84]) T('long tail ' + w, 'x abc&shy;d&shy;e&shy;f', `width:${w}px`);
T('min', 'abc&shy;defgh ab', 'width:min-content');
T('min2', 'abcdefg&shy;h', 'width:min-content');
T('max', 'abc&shy;def', 'width:max-content');

for (const c of ['"="', '"-"', '""', '"->"', 'auto']) T('char ' + c, 'abc&shy;def', `width:60px;hyphenate-character:${c}`);
T('none', 'abc&shy;def', 'width:50px;hyphens:none');
T('manual', 'abc&shy;def', 'width:50px;hyphens:manual');
T('auto', 'abc&shy;def', 'width:50px;hyphens:auto');
T('spacing', 'abc&shy;def', 'width:80px;letter-spacing:4px');
T('spacing fit', 'abc&shy;def', 'width:63px;letter-spacing:4px');
T('spacing fit2', 'abc&shy;def', 'width:64px;letter-spacing:4px');
T('justify', 'ab cd&shy;ef gh', 'width:80px;text-align:justify');
T('left', 'abc&shy;def', 'width:60px;text-align:left');
T('center', 'abc&shy;def', 'width:60px;text-align:center');
T('b after', 'abc&shy;<b>def</b>', 'width:60px');
T('b before', '<b>abc&shy;</b>def', 'width:60px');
T('shy between', '<b>abc</b>&shy;def', 'width:60px');
T('shy between big', '<span style="font-size:10px">abc</span>&shy;def', 'width:60px');
T('b big', '<span style="font-size:10px">abc&shy;</span>def', 'width:45px');
T('pad', '<span style="padding-right:10px">abc&shy;</span>def', 'width:60px');
T('pad2', 'abc&shy;<span style="padding-left:10px">def</span>', 'width:60px');
T('space', 'abc&shy; def', 'width:60px');
T('br', 'abc&shy;<br>def', 'width:60px');
T('end', 'abc&shy;', 'width:60px');
T('two', 'abc&shy;&shy;def', 'width:60px');
T('start', '&shy;abc def', 'width:60px');
T('after space', 'abc &shy;def', 'width:60px');
T('dash', 'abc-&shy;def', 'width:60px');
T('anywhere', 'abcdef&shy;gh', 'width:60px;overflow-wrap:anywhere');
T('anywhere 72', 'abcdef&shy;gh', 'width:72px;overflow-wrap:anywhere');
T('break-all', 'abc&shy;def', 'width:40px;word-break:break-all');
T('break-all 48', 'abc&shy;def', 'width:48px;word-break:break-all');
T('nowrap', 'abc&shy;def', 'width:60px;white-space:nowrap');
T('pre-wrap', 'abc&shy;def', 'width:60px;white-space:pre-wrap');
T('ib', 'abc&shy;<span style="display:inline-block;width:20px;height:5px"></span>', 'width:60px');
T('ib 50', 'abc&shy;<span style="display:inline-block;width:20px;height:5px"></span>x', 'width:50px');
T('word 47', 'zz abc&shy;def', 'width:80px');
T('word next', 'zz abc&shy;def', 'width:84px');
T('indent', 'abc&shy;def', 'width:60px;text-indent:12px');
T('indent2', 'abc&shy;def', 'width:60px;text-indent:13px');
T('balance', 'aa bb cc dd&shy;ee ff', 'width:100px;text-wrap:balance');
T('upper', 'abc&shy;def', 'width:60px;text-transform:uppercase');

for (const w of [72, 73, 74, 84, 85, 86, 96, 97]) T('space fit ' + w, 'zz abc&shy; def', `width:${w}px`);
T('space wrap', 'abc&shy; def', 'width:60px;white-space:pre-wrap');
T('space wrap2', 'zz abc&shy; def', 'width:80px;white-space:pre-wrap');
T('box space', '<b>abc&shy;</b> def', 'width:60px');
T('space box', 'abc&shy;<b> def</b>', 'width:60px');
T('nowrap in', '<span style="white-space:nowrap">abc&shy;</span>def', 'width:60px');
T('nowrap after', 'abc&shy;<span style="white-space:nowrap">def</span>', 'width:60px');
T('nowrap space', '<span style="white-space:nowrap">abc&shy;</span> def', 'width:60px');
T('min any', 'abc&shy;def', 'width:min-content;overflow-wrap:anywhere');
T('min all', 'abc&shy;def', 'width:min-content;word-break:break-all');
T('min bw', 'abc&shy;def', 'width:min-content;word-break:break-word');
T('min none', 'abc&shy;def', 'width:min-content;hyphens:none');
T('min char', 'abc&shy;def', 'width:min-content;hyphenate-character:"=="');
T('min empty', 'abc&shy;def', 'width:min-content;hyphenate-character:""');
T('min two', 'ab&shy;cd&shy;efgh', 'width:min-content');
T('min space', 'abc&shy; def', 'width:min-content');
for (const w of [60, 73, 85, 97, 98]) T('float ' + w, '<span style="float:left;width:25px;height:10px"></span>abc&shy;def gh', `width:${w}px;text-align:left`);
for (const w of [85, 97, 109, 121]) T('float mid ' + w, 'zz abc&shy;<span style="float:left;width:25px;height:10px"></span>def gh', `width:${w}px;text-align:left`);
T('narrow float', '<span style="float:left;width:25px;height:10px"></span>abcd&shy;ef', 'width:80px;text-align:left');
T('narrow float 2', '<span style="float:left;width:25px;height:10px"></span>abcd&shy;ef', 'width:90px;text-align:left');
T('any long', 'abcdefgh&shy;ij', 'width:61px;overflow-wrap:anywhere');
T('any 62', 'abcde&shy;fghij', 'width:62px;overflow-wrap:anywhere');
T('any 74', 'abcdef&shy;gh', 'width:74px;overflow-wrap:anywhere');
T('any after', 'zz abcdef&shy;gh', 'width:74px;overflow-wrap:anywhere');
T('any two', 'abc&shy;def&shy;ghi', 'width:40px;overflow-wrap:anywhere');
T('any 86', 'abcd&shy;ef&shy;ghijkl', 'width:86px;overflow-wrap:anywhere');
T('wbr', 'abc&shy;<wbr>def', 'width:60px');
T('zwsp', 'abc&shy;\u200bdef', 'width:60px');
T('abs', 'abc&shy;<i style="position:absolute"></i>def', 'width:60px');
T('img', 'abc&shy;<img style="width:20px;height:5px">', 'width:50px');
T('just 3', 'ab cd&shy;ef gh ij', 'width:90px;text-align:justify');
T('just box', 'ab <b>cd&shy;</b>ef gh ij', 'width:90px;text-align:justify'); 
T('neg', 'abc&shy;def', 'width:60px;letter-spacing:-2px');
T('word sp', 'ab cd&shy;ef', 'width:90px;word-spacing:5px');
H('h', 'abc&shy;def', 'width:60px'); 
const R = (name, html, style, a, b) => { const p = document.createElement('p'); p.innerHTML = html; p.style.cssText = 'width:60px;text-align:left;' + (style || ''); r.append(p); const g = document.createRange(); const t = p.firstChild; g.setStart(t, a); g.setEnd(t, b); out.push(name + ' = ' + [...g.getClientRects()].map(x => [x.left, x.top, x.width, x.height].map(v => v.toFixed(1)).join(',')).join(' ')); p.remove(); };
for (const [a, b] of [[0, 3], [0, 4], [3, 4], [4, 5], [4, 7], [0, 7], [5, 7], [4, 4], [3, 3]]) R(`range ${a} ${b}`, 'abc&shy;def', '', a, b);
for (const [a, b] of [[0, 1], [1, 2], [2, 3], [0, 3]]) R(`range of two letters for one ${a} ${b}`, 'a\xdfa', 'width:12px;word-break:break-all;text-transform:uppercase', a, b);
for (const c of ['auto', '"x"', '""', '"a" "b"', 'x', '-', 'none', "'\\201c'", 'inherit', 'initial']) { const e = document.createElement('p'); e.style.setProperty('hyphenate-character', c); r.append(e); const s = getComputedStyle(e); out.push(`css ${c} = ${e.style.cssText} | ${s.hyphenateCharacter} | ${s.webkitHyphenateCharacter}`); e.remove(); }
{ const e = document.createElement('p'); e.style.setProperty('-webkit-hyphenate-character', '"q"'); out.push('css alias = ' + e.style.cssText + ' ' + e.style.webkitHyphenateCharacter + ' ' + e.style.length + ' ' + e.style[0]); }
out.push('supports = ' + [CSS.supports('hyphenate-character', '"x"'), CSS.supports('hyphenate-character: auto'), CSS.supports('-webkit-hyphenate-character: auto')]);
// The line breaks of text-wrap in words of several parts. Each word has a letter spacing of its
// own, so that no two plans cost the same. Chrome shows no hyphen in front of the end of an
// element in a planned line; swb does, so only the texts are compared.
const PARTS = ['von', 'und', 'der', 'ist', 'im', 'Ge-schwin-dig-keit', 'Rechts-schutz-ver-si-che-rung',
  'Kin-der-gar-ten', 'Bun-des-re-gie-rung', 'Auto-mo-bil', 'Welt-meis-ter-schaft', 'a-b-c', 'Stadt'];
let seed = 20;
const rnd = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor(seed / 65536) % n; };
const forms = {
  inside: (w) => w.replaceAll('-', S),
  ends: (w) => w.split('-').join(`${S}</b><b>`),
  starts: (w) => w.split('-').join(`</b><b>${S}`),
};
for (let i = 0; i < 60; i++) {
  const form = Object.keys(forms)[[0, 0, 0, 1, 2][i % 5]], wrap = i % 2 ? 'balance' : 'pretty';
  const words = Array.from({ length: 4 + rnd(11) }, () => PARTS[rnd(PARTS.length)]);
  const html = words.map((w) => `<i style="letter-spacing:${rnd(9) / 8}px">${forms[form](w)}</i>`);
  const style = `width:${100 + rnd(900) / 4}px;text-align:left;text-wrap:${wrap}`;
  const p = add(html.join(' '), style);
  out.push(`${wrap} ${form} ${i} = ` + lines(p).replace(/\[.*?\] ?/g, '|'));
  p.remove();
}
return out.join('\n');
})()
