// pseudo-elements and links of a foreignObject
(() => {
  const out = [], host = document.createElement('div');
  document.body.append(host);
  const say = (name, ...v) => out.push(name + ' = ' + v.join(' | '));
  const style = '<style>.p::before{content:"[";color:rgb(255,0,0)}.p::after{content:"]";counter-increment:x}.p{counter-reset:x 3}.l{display:list-item}.p::marker{color:rgb(0,0,255)}i.c::before{content:counter(x)}</style>';
  const set = (s) => { host.innerHTML = style + `<svg id=s width=300 height=200>${s}</svg>`; };
  const $ = (id) => document.getElementById(id);
  const ps = (e, p) => { const c = getComputedStyle(e, p); return [c.content, c.color, c.display, c.width].join(','); };
  set('<foreignObject id=f class=p width=100 height=50>in<i id=i class=c></i></foreignObject><g id=g class=p></g><text id=t class=p x=10 y=90>tt</text><rect id=r class=p width=10 height=10 />');
  for (const id of ['f', 'g', 't', 'r']) say('pseudos ' + id, ps($(id), '::before'), ps($(id), '::after'));
  say('counter', ps($('i'), '::before'), $('i').getBoundingClientRect().x > 20);
  set('<foreignObject id=f class="p l" width=100 height=50>in</foreignObject>');
  say('list item', getComputedStyle($('f')).display, ps($('f'), '::marker'));
  set('<a id=a href="#x"><text id=t y=20>t</text></a><a id=n><text>t</text></a><foreignObject id=f y=30 width=100 height=50><a id=h href="#x">link</a><text id=ht>x</text><svg width=20 height=20><a id=b href="#x"><text id=bt>x</text></a></svg></foreignObject>');
  for (const id of ['a', 'n', 'h', 'b']) { const c = getComputedStyle($(id)); say('link ' + id, c.color, c.textDecorationLine, c.cursor); }
  for (const id of ['t', 'ht', 'bt']) { const c = getComputedStyle($(id)); say('text ' + id, c.display, c.whiteSpace); }
  $('a').style.color = 'red'; $('a').style.color = 'revert';
  say('revert', getComputedStyle($('a')).color);
  $('a').setAttribute('color', 'lime'); $('a').style.color = '';
  say('attribute', getComputedStyle($('a')).color);
  $('t').setAttribute('display', 'none'); say('display attribute', getComputedStyle($('t')).display);
  host.remove();
  return out.join('\n');
})()
