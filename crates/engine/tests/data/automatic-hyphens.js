// Lines of texts with `hyphens: auto`: `|` is between two lines, `~` stands for a soft hyphen.
// The widths are in characters of 12.002 px.
(() => {
const out = [], r = document.getElementById('r');
const add = (html, style, lang) => {
  const p = document.createElement('p');
  if (lang !== undefined) p.lang = lang;
  p.style.cssText = style;
  p.innerHTML = html;
  r.append(p);
  return p;
};
const width = (w) => `width:${w * 12.002 + 0.1}px;`;
const lines = (p) => {
  const walker = document.createTreeWalker(p, NodeFilter.SHOW_TEXT);
  let node, y = null, text = '';
  while ((node = walker.nextNode())) for (let i = 0; i < node.length; i++) {
    const range = document.createRange(), ch = node.data[i];
    range.setStart(node, i);
    range.setEnd(node, i + 1);
    const box = [...range.getClientRects()].pop();
    // White space at the end of a line has no place of its own.
    if (!box || ch === ' ') {
      if (ch === ' ') text += ' ';
      continue;
    }
    if (y !== null && box.top > y + 5) text += '|';
    y = box.top;
    text += ch === '\xad' ? '~' : ch;
  }
  return text.replace(/ \|/g, '|');
};
const L = (name, html, style, widths, lang) => {
  for (const w of widths) {
    const p = add(html, width(w) + style, lang);
    out.push(`${name} ${w} = ${lines(p)}`);
    p.remove();
  }
};
const S = (html, style = '', lang) => {
  const p = add(html, 'width:min-content;' + style, lang);
  out.push(`smallest ${style}${lang ? lang + ' ' : ''}${html} = ${(p.getBoundingClientRect().width / 12.002).toFixed(1)}`);
  p.remove();
};
const R = (a, b) => Array.from({ length: b - a + 1 }, (_, i) => a + i);

// The places in a word, and the rest of it on the next line.
L('word', 'considerations', '', R(3, 15));
L('two', 'an considerations of', '', R(3, 20));
L('long', 'the international internationalization of', '', R(5, 24));
L('soft', 'considera&shy;tions internationalization', '', R(5, 26));
L('indent', 'considerations of it', 'text-indent:36px', R(6, 20));
L('character', 'an considerations of', 'hyphenate-character:"=="', R(5, 18));
L('float', '<span style="float:left;width:24px;height:30px"></span>an considerations of internationalization', '', R(8, 24));
L('anywhere', 'an considerations of', 'overflow-wrap:anywhere', R(2, 16));
L('break-all', 'an considerations of', 'word-break:break-all', [4, 8, 12]);
L('none', 'an considerations of', 'hyphens:none', [8, 12]);
L('manual', 'an considerations of', 'hyphens:manual', [8, 12]);
L('no wrap', 'an considerations of', 'white-space:nowrap', [8]);
L('pre-wrap', 'an considerations  of', 'white-space:pre-wrap', R(7, 18));
L('clamp', 'an considerations of internationalization', 'display:-webkit-box;-webkit-box-orient:vertical;-webkit-line-clamp:2;overflow:hidden', R(8, 20));

// What stands around the word.
const near = ['a (considerations), b', 'a considerations... b', 'a considerations-well b', 'a well-considerations b',
  'a considerations/considerations b', 'a “considerations” b', 'a considerations_considerations b',
  'a considerations.considerations b', 'a considerations&nbsp;b', 'a <b>considerations</b>, b', 'a <b>considerations</b>well b',
  'a con<b>sider</b>ations b', 'a <b>considerations</b> b', 'a considerations<i></i> b', 'a <i></i>considerations b',
  'an considerations', 'an considerations.', 'an <b>considerations</b>', 'an considerations<br>of', 'of<br>an considerations<br>',
  'see http://considerations.com b'];
for (const html of near) L(html, html, '', [7, 9, 12, 14, 15, 16, 17]);
for (const html of near.concat(['considerations..', '(considerations).', 'considerations/of', 'an considerations.'])) S(html);
S('considerations', 'overflow-wrap:anywhere;');
S('considerations', 'overflow-wrap:break-word;');
S('considerations', 'hyphenate-character:"==";');
S('considerations of', 'text-indent:36px;');

// Capitals: an English word with one at its start can be a name.
for (const html of ['a Considerations b', 'a (Considerations) b', 'a _Considerations b', 'a of/Considerations b', 'a CONSIDERATIONS b',
  'a well-Considerations b', 'a 1Considerations b', 'a cConsiderations b']) {
  L(html, html, '', [7, 10, 13]);
  S(html);
}
L('upper', 'a considerations b', 'text-transform:uppercase', [7, 10, 13]);
L('capital', 'a considerations b', 'text-transform:capitalize', [7, 10, 13]);

// Languages: of the element or a parent, with subtags and in capitals, and none.
for (const [lang, text] of [['de', 'die Geschwindigkeit der Straßenbahnhaltestelle'], ['de-AT', 'Geschwindigkeit'],
  ['hr', 'najneobjašnjivijima Prijestolonasljednica'], ['HR-hr', 'najneobjašnjivijima'], ['EN', 'considerations'],
  ['', 'considerations'], ['xx', 'considerations']]) L('lang ' + lang, text, '', [6, 9, 12, 16], lang);
L('lang parent', 'considerations', '', [8]);
L('lang child', 'an <b lang="xx">considerations</b> considerations', '', [8]);
const child = add('<b>Geschwindigkeit</b>', width(9), 'xx');
out.push('before = ' + lines(child));
child.lang = 'de';
out.push('lang set = ' + lines(child));
child.removeAttribute('lang');
out.push('lang removed = ' + lines(child));
child.remove();

// Random texts, also with planned breaks.
let seed = 7;
const random = (n) => {
  seed = (seed * 1103515245 + 12345) % 2147483648;
  return Math.floor(seed / 65536) % n;
};
const words = ('considerations table of an the water development and information a responsibility it university with government ' +
  'by operation environment line administration for communication text').split(' ');
for (let k = 0; k < 150; k++) {
  const text = Array.from({ length: 3 + random(9) }, () => words[random(words.length)]).join(' ');
  const wrap = ['wrap', 'balance', 'pretty'][k % 3];
  L(`${wrap} ${k}`, text, `text-wrap:${wrap}`, [9 + random(26)]);
}
return out.join('\n');
})()
