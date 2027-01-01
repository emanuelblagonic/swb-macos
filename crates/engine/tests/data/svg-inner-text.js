// innerText with SVG
(() => {
  const out = [], P = document.getElementById('p') || document.body;
  const put = (name, html) => { P.innerHTML = '<div>a</div>' + html + '<div>z</div>'; out.push(name + ' = ' + JSON.stringify(P.innerText)); P.innerHTML = '' };
  put('text', '<svg><text y=20>one</text></svg>');
  put('texts', '<svg><text y=20>one</text><text y=40>two</text></svg>');
  put('tspan', '<svg><text y=20>one<tspan>in</tspan></text></svg>');
  put('loose', '<svg>loose<g>in g</g></svg>');
  put('title', '<svg><title>title</title><desc>desc</desc><text y=20>one</text></svg>');
  put('title in text', '<svg><text y=20>one<title>title</title></text></svg>');
  put('style', '<svg><style>.a{}</style><script>1</scr' + 'ipt><text y=20>one</text></svg>');
  put('defs', '<svg><defs><text y=20>one</text></defs><symbol><text>two</text></symbol></svg>');
  put('pattern', '<svg><pattern id=q><text y=20>one</text></pattern><clipPath><text>two</text></clipPath><mask><text>three</text></mask><marker><text>four</text></marker></svg>');
  put('use', '<svg><text id=u y=20>one</text><use href=#u></use></svg>');
  put('a in text', '<svg><text y=20>one<a href=#x>link</a></text></svg>');
  put('a', '<svg><a href=#x><text y=20>one</text></a></svg>');
  put('unknown', '<svg><foo><text y=20>one</text></foo><foo>two</foo></svg>');
  put('b in svg', '<svg id=s></svg>');
  put('fo', '<svg><foreignObject width=100 height=100>loose<div>one</div><p>two</p></foreignObject></svg>');
  put('fo no size', '<svg><foreignObject>loose<div>one</div></foreignObject></svg>');
  put('fo in defs', '<svg><defs><foreignObject width=9 height=9>loose<div>one</div></foreignObject></defs></svg>');
  put('fo in switch', '<svg><switch><foreignObject width=9 height=9 requiredExtensions="http://www.w3.org/1999/xhtml">loose</foreignObject><text>two</text></switch></svg>');
  put('switch', '<svg><switch><text>one</text><text>two</text></switch></svg>');
  put('inline', 'b<svg><text y=20>one</text></svg>c');
  put('inline fo', 'b<svg><foreignObject width=99 height=99>one</foreignObject></svg>c');
  put('hidden', '<svg><text visibility=hidden y=20>one</text><text display=none>two</text></svg>');
  put('nested', '<svg><svg><text y=20>one</text>loose</svg></svg>');
  put('textPath', '<svg><path id=k d="M0 20h100"/><text><textPath href=#k>one</textPath></text><text><textPath href=#none>two</textPath></text></svg>');
  put('spaces', '<svg>\n <text y=20> one  two </text>\n <text y=20>\n three\n </text>\n</svg>');
  return out.join('\n');
})()
