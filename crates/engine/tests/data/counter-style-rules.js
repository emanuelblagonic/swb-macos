// `@counter-style` in the CSSOM, and the values of `list-style-type` and `counter()`.

(() => { const E = (f) => { try { return f(); } catch (e) { return e.name; } };
const out = [];
const rules = [...document.getElementById('s').sheet.cssRules];
for (const r of rules) if (r.constructor.name === 'CSSCounterStyleRule') out.push('rule ' + r.name + ' = ' + r.cssText);
const all = rules.find(r => r.name === 'all');
out.push('type = ' + all.type + ' ' + all.constructor.name + ' ' + Object.prototype.toString.call(all));
out.push('props = ' + Object.getOwnPropertyNames(CSSCounterStyleRule.prototype).join());
for (const k of ['name','system','negative','prefix','suffix','range','pad','speakAs','fallback','symbols','additiveSymbols']) out.push('get ' + k + ' = ' + JSON.stringify(all[k]));
const empty = rules.find(r => r.name === 'foo');
for (const k of ['name','system','negative','prefix','suffix','range','pad','speakAs','fallback','symbols','additiveSymbols']) out.push('get foo ' + k + ' = ' + JSON.stringify(empty[k]));
const set = (r, k, v) => { const b = r.cssText; const e = E(() => { r[k] = v; return 'ok'; }); out.push(out.length + ' set ' + k + ' ' + JSON.stringify(v) + ' = ' + e + ' ' + (b === r.cssText ? 'same' : r.cssText)); };
const S = (t) => { const s = document.createElement('style'); s.textContent = t; document.head.append(s); return s.sheet.cssRules[0]; };
let r = S('@counter-style q { system: cyclic; symbols: a b }');
set(r, 'system', 'numeric'); set(r, 'system', 'cyclic'); set(r, 'system', 'fixed'); set(r, 'symbols', 'x'); set(r, 'symbols', ''); set(r, 'symbols', '"q" w'); set(r, 'suffix', '":"'); set(r, 'suffix', ''); set(r, 'suffix', 'bad bad'); set(r, 'name', 'qq'); set(r, 'name', 'decimal'); set(r, 'name', 'none'); set(r, 'name', 'a b'); set(r, 'range', '1 2, 3 4'); set(r, 'range', 'auto'); set(r, 'range', '5 1'); set(r, 'pad', '3 "x"'); set(r, 'fallback', 'none'); set(r, 'fallback', 'Lower-Roman'); set(r, 'negative', 'a b c'); set(r, 'negative', '"a" "b"'); set(r, 'speakAs', 'bullets'); set(r, 'speakAs', 'spell-out'); set(r, 'speakAs', 'foo'); set(r, 'speakAs', 'none'); set(r, 'additiveSymbols', '5 V, 1 I'); set(r, 'prefix', '"p"');
r = S('@counter-style q2 { system: fixed 3; symbols: a b }');
set(r, 'system', 'fixed 5'); set(r, 'system', 'fixed'); set(r, 'system', 'extends decimal');
r = S('@counter-style q3 { system: numeric; symbols: a b }');
set(r, 'symbols', 'a'); set(r, 'symbols', 'a b c');
r = S('@counter-style q4 { system: extends decimal }');
set(r, 'system', 'extends lower-roman'); set(r, 'symbols', 'a b'); set(r, 'additiveSymbols', '1 a');
r = S('@counter-style q5 { system: additive; additive-symbols: 1 a }');
set(r, 'additiveSymbols', '5 v, 1 b'); set(r, 'symbols', 'a'); set(r, 'additiveSymbols', 'a');
r = S('@counter-style q6 { symbols: a }');
set(r, 'system', 'cyclic'); set(r, 'system', 'symbolic');
r = S('@counter-style q7 { }');
set(r, 'system', 'cyclic'); set(r, 'system', 'symbolic');
const sheet = document.getElementById('s').sheet;
for (const t of ['@counter-style ins { system: cyclic; symbols: z }', '@counter-style decimal { }', '@counter-style { }', '@counter-style x;']) out.push('insert ' + t + ' = ' + E(() => { const n = sheet.insertRule(t, 0); const c = sheet.cssRules[0].cssText; return n + ' ' + c; }));
const d = document.getElementById('d');
const P = (p, v) => { d.style.cssText = ''; d.style.setProperty(p, v); out.push('style ' + p + ': ' + v + ' = ' + JSON.stringify(d.style.getPropertyValue(p)) + ' ' + JSON.stringify(getComputedStyle(d).getPropertyValue(p)) + ' ' + d.style.cssText + ' ' + CSS.supports(p, v)); };
for (const v of ['"- "', "'a\"b'", 'foo', 'Foo', 'DECIMAL', 'Lower-Latin', 'lower-alpha', 'upper-latin', 'hebrew', 'none', '""', 'inherit', 'default', 'symbols("*")', 'symbols(cyclic "*" "+")', 'a b', '5', 'khmer', 'cambodian', 'armenian', 'urdu', 'binary', 'auto', 'disclosure-open', 'japanese-informal', 'cjk-ideographic', 'trad-chinese-informal', '\\31 a', 'NONE']) P('list-style-type', v);
for (const v of ['"- "', 'inside "x"', '"x" none', 'none "x"', 'none foo', 'foo none inside', 'foo bar', '"x" "y"', 'none none', 'none none foo', 'foo']) P('list-style', v);
for (const v of ['counter(c, foo)', 'counter(c, "x")', 'counter(c, none)', 'counter(c, DECIMAL)', 'counter(c, decimal)', 'counter(c, symbols("*"))', 'counters(c, ".", hebrew)', 'counter(c, disc)', 'counter(c, lower-latin)', 'counters(c, "", decimal)']) P('content', v);

// Which rule of a name counts: the width of a marker and the text that is as wide.
const ruler = document.getElementById('t'), width = (s) => { ruler.textContent = s; return ruler.getBoundingClientRect().width; };
for (const n of ['ext', 'ext2', 'ext3', 'cont', 'layered', 'layered2', 'lay2']) {
  const item = document.getElementById('i'); item.parentNode.parentNode.style.listStyle = 'inside ' + n;
  const x = item.getBoundingClientRect().left - 8;
  out.push('marker ' + n + ' = ' + ['1. ', 'm', 'mm', 'mmm', 'mmmm', 'mmmmm', 'ammmmmm', '1mmmmmm', 'a. ', 'none1. '].find(s => Math.abs(width(s) - x) < .1));
}
document.getElementById('i').parentNode.parentNode.style.listStyle = '';

// What a change of the rules shows: the text whose width the counter and the marker have.
// (Chrome 159 keeps the text of a counter until its element gets a new box.)
const live = document.getElementById('live'), L = live.sheet, q = () => L.cssRules[0], text = document.getElementById('t');
const shown = (n) => { const w = (s) => { text.textContent = s; return text.getBoundingClientRect().width; }, T = ['7', 'm', 'mm', 'mmm', 'mmmm', 'mmmmm', '1. ', 'R']; const x = document.getElementById('m'); x.style.display = 'none'; x.getBoundingClientRect(); x.style.display = ''; const a = document.getElementById('m').getBoundingClientRect().width, b = document.getElementById('i').getBoundingClientRect().left - 8; out.push('shown ' + n + ' = ' + T.find(s => Math.abs(w(s) - a) < .1) + ' ' + T.find(s => Math.abs(w(s) - b) < .1)); };
shown('at first');
q().symbols = '"mm"'; shown('symbols');
q().suffix = '"mm"'; shown('suffix');
q().name = 'other'; shown('name');
q().name = 'live'; shown('name again');
L.insertRule('@counter-style live { system: cyclic; symbols: mmm; suffix: "" }', 1); shown('a later rule');
L.deleteRule(1); shown('without it');
L.insertRule('@media print { @counter-style live { system: cyclic; symbols: mmm; suffix: "" } }', 1); shown('for print');
L.cssRules[1].media.mediaText = 'screen'; shown('for the screen');
L.cssRules[1].insertRule('@counter-style live { system: extends lower-roman; suffix: "" }', 1); shown('in @media');
L.disabled = true; shown('disabled');
L.disabled = false; shown('enabled');
live.textContent = '@counter-style live { system: cyclic; symbols: mmmm; suffix: "" }'; shown('new text');
live.remove(); shown('removed');
document.head.insertAdjacentHTML('beforeend', '<style>@counter-style live { system: cyclic; symbols: mmmmm; suffix: "" }</style>'); shown('a new sheet');
return out.join('\n'); })()
