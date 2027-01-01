// Values of the SVG geometry properties and of the markers.
(()=>{
const out=[]; const t=document.getElementById('t'),p=document.getElementById('p'),g=document.getElementById('g'),h=document.getElementById('h');
const q=(name,vals,el=t)=>{ for(const v of vals){ el.removeAttribute('style'); el.style.setProperty(name,v); const s=el.style.getPropertyValue(name); out.push(name+': '+v+' = '+(s||'invalid')+' | '+getComputedStyle(el).getPropertyValue(name)); el.removeAttribute('style'); } };
q('x',['5px','5','0','-5px','10%','calc(10% + 1px)','auto','1em','none','initial','unset']);
q('y',['5px','-5%']);
q('cx',['5px','-5px','10%']); q('cy',['3px']);
q('r',['5px','5','-5px','10%','auto','calc(1px - 5px)','min(5px,1px)','initial']);
q('rx',['5px','-5px','10%','auto','5']); q('ry',['5px','auto']);
q('d',['none','path("M0 0L5 5")','path("m0 0h5v5z")','path(evenodd,"M0 0L5 5")','path("")','path("foo")','url(#a)','inherit','initial','unset','revert','revert-layer','path("M0 0 A5 5 0 0 1 10 10 C1 2 3 4 5 6 S 1 2 3 4 Q 1 2 3 4 T 5 6")'],p);
for (const n of ['marker-start','marker-mid','marker-end']) q(n,['none','url(#a)','url("#a")','url(#a) none','auto','url(https://x.test/b.svg#c)'],p);
q('marker',['none','url(#a)','url(#a) url(#b)','inherit'],p);
q('transform-box',['fill-box','stroke-box','view-box','border-box','content-box','padding-box','margin-box'],p);
q('fill',['context-fill','context-stroke','context-fill red','CONTEXT-FILL'],p);
q('stroke',['context-fill','context-stroke'],p);
p.style.cssText='marker-start:url(#a);marker-mid:url(#a);marker-end:url(#a)'; out.push('shorthand = '+p.style.cssText+' | '+p.style.marker+' | '+getComputedStyle(p).marker);
p.style.cssText='marker-start:url(#a);marker-mid:url(#b);marker-end:url(#a)'; out.push('shorthand mixed = '+p.style.cssText+' | '+p.style.marker+' | '+getComputedStyle(p).marker);
p.style.cssText='marker:url(#a);marker-mid:none'; out.push('shorthand then one = '+p.style.cssText);
p.style.cssText='';
g.style.marker='url(#a)'; out.push('inherits = '+getComputedStyle(p).markerMid+' '+getComputedStyle(g).markerMid); g.style.cssText='x:5px;r:6px;d:path("M0 0H1")'; out.push('does not inherit = '+getComputedStyle(p).x+' '+getComputedStyle(p).r+' '+getComputedStyle(p).d); g.style.cssText='';
const hs=getComputedStyle(h); out.push('div = '+['x','y','cx','cy','r','rx','ry','d','marker-start','marker','transform-box'].map(n=>n+' '+hs.getPropertyValue(n)).join(' | '));
h.style.cssText='x:10%;r:1em;rx:2em;d:path("M0 0h1")'; out.push('div set = '+['x','r','rx','d'].map(n=>n+' '+hs.getPropertyValue(n)).join(' | '));
out.push('names = '+['cx','cy','d','marker','markerStart','markerMid','markerEnd','r','rx','ry','x','y','transformBox'].map(n=>n+' '+(n in h.style)).join(' '));
out.push('listed = '+[...hs].filter(n=>/^(c?[xyr]|r[xy]|d|marker.*|transform-box)$/.test(n)).join(' '));
// attributes
const at=(name,html)=>{ g.innerHTML=html; const e=g.firstElementChild, s=getComputedStyle(e); out.push(name+' = '+['x','y','width','height','cx','cy','r','rx','ry','d'].map(n=>n+' '+s.getPropertyValue(n)).join(' ')); };
at('circle attrs','<circle x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('rect attrs','<rect x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('ellipse attrs','<ellipse x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('path attrs','<path x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('image attrs','<image x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('foreignObject attrs','<foreignObject x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('use attrs','<use x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('svg attrs','<svg x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('text attrs','<text x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('g attrs','<g x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('mask attrs','<mask x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('pattern attrs','<pattern x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('gradient attrs','<radialGradient x=1 y=2 width=3 height=4 cx=5 cy=6 r=7 rx=8 ry=9 d="M0 0H1"/>');
at('negative circle','<circle cx=-5 cy=-6 r=-7 />'); at('negative rect','<rect x=-5 y=-6 width=-7 height=-8 rx=-1 ry=-2 />');
at('percent rect','<rect x=5% y=6% width=7% height=8% rx=1% ry=2% />'); at('bad rect','<rect x=a y=5q width=foo height="5 px" rx=auto ry=""/>');
at('calc rect','<rect x="calc(5px + 1%)" y="calc(1px)" width="calc(10% + 5px)" height="1e1" rx=".5" ry="+3"/>');
at('rule and attribute','<circle cx=5 r=7 style="cx:9px;r:auto"/>');
at('d bad','<path d="M0 0H1 foo L5 5"/>'); at('d empty','<path d=""/>'); at('d relative','<path d="m1 1h5v5z"/>');
return out.join('\n');
})()
