// The boxes, matrices, computed values and hits of inline SVG.
(()=>{
const out=[];
const r=x=>typeof x==='number'?+(Math.round(x*100)/100):x;
const box=b=>[b.x,b.y,b.width,b.height].map(r).join(' ');
const host=document.getElementById('host');
const cases=[
['nested plain','<svg id=a x=20 y=10 width=100 height=60><rect id=b width=50 height=30 /></svg>'],
['nested default size','<svg id=a x=20 y=10><rect id=b width="50%" height="50%"/></svg>'],
['nested percent','<svg id=a x="10%" y="10%" width="50%" height="25%"><rect id=b width="100%" height="100%"/></svg>'],
['nested viewBox','<svg id=a x=20 y=10 width=100 height=60 viewBox="0 0 10 10"><rect id=b width=10 height=10 /></svg>'],
['nested viewBox none','<svg id=a width=100 height=60 viewBox="5 5 10 10" preserveAspectRatio=none><rect id=b x=5 y=5 width=10 height=10 /></svg>'],
['nested clipped','<svg id=a x=20 y=10 width=30 height=30><rect id=b width=150 height=80 /></svg>'],
['nested visible','<svg id=a x=20 y=10 width=30 height=30 overflow=visible><rect id=b width=150 height=80 /></svg>'],
['nested transform','<svg id=a x=20 y=10 width=30 height=30 transform="translate(40 0) scale(2)"><rect id=b width=30 height=30 /></svg>'],
['nested css transform','<svg id=a x=20 y=10 width=30 height=30 style="transform:translate(40px,0) scale(2)"><rect id=b width=30 height=30 /></svg>'],
['nested css size','<svg id=a x=20 y=10 width=30 height=30 style="width:80px;height:50px"><rect id=b width="100%" height="100%"/></svg>'],
['nested css x','<svg id=a x=20 y=10 width=30 height=30 style="x:80px;y:50px"><rect id=b width="100%" height="100%"/></svg>'],
['nested zero','<svg id=a x=20 y=10 width=0 height=30><rect id=b width=30 height=30 /></svg>'],
['nested negative','<svg id=a x=20 y=10 width=-5 height=30><rect id=b width=30 height=30 /></svg>'],
['nested auto','<svg id=a x=20 y=10 width=auto height=auto><rect id=b width="50%" height="50%"/></svg>'],
['nested in g','<g transform="translate(10 10)"><svg id=a x=20 y=10 width=30 height=30><rect id=b width=30 height=30 /></svg></g>'],
['nested empty','<svg id=a x=20 y=10 width=30 height=30></svg><rect id=b x=1 y=1 width=1 height=1 />'],
['nested border and padding','<svg id=a x=20 y=10 width=30 height=30 style="padding:10px;border:5px solid;background:red;margin:10px"><rect id=b width="100%" height="100%"/></svg>'],
['use of svg','<svg id=s x=5 y=5 width=30 height=30 viewBox="0 0 10 10"><rect id=b width=10 height=10 /></svg><use id=a href="#s" x=50 y=10 width=60 height=60 />'],
['use of svg without size','<svg id=s x=5 y=5 width=30 height=30 viewBox="0 0 10 10"><rect id=b width=10 height=10 /></svg><use id=a href="#s" x=50 y=10 />'],
['svg twice','<svg id=a x=20 y=10 width=100 height=60 viewBox="0 0 50 30"><svg id=b x=10 y=10 width=20 height=10 viewBox="0 0 2 1"><rect id=c width=2 height=1 /></svg></svg>'],
['switch first','<switch id=a><rect id=b width=10 height=10 /><rect id=c width=50 height=50 /></switch>'],
['switch language','<switch id=a><rect id=b width=10 height=10 systemLanguage="xx" /><rect id=c width=50 height=50 systemLanguage="de, en"/><rect id=d width=90 height=90 /></switch>'],
['switch region','<switch id=a><rect id=b width=10 height=10 systemLanguage="en-GB" /><rect id=c width=50 height=50 systemLanguage="en-US"/><rect id=d width=90 height=90 /></switch>'],
['switch empty language','<switch id=a><rect id=b width=10 height=10 systemLanguage="" /><rect id=c width=50 height=50 /></switch>'],
['switch extension','<switch id=a><rect id=b width=10 height=10 requiredExtensions="http://x.y/z" /><rect id=c width=50 height=50 requiredExtensions=""/></switch>'],
['switch xhtml extension','<switch id=a><rect id=b width=10 height=10 requiredExtensions="http://www.w3.org/1999/xhtml" /><rect id=c width=50 height=50 /></switch>'],
['switch mathml extension','<switch id=a><rect id=b width=10 height=10 requiredExtensions="http://www.w3.org/1998/Math/MathML" /><rect id=c width=50 height=50 /></switch>'],
['switch features','<switch id=a><rect id=b width=10 height=10 requiredFeatures="http://x.y/z" /><rect id=c width=50 height=50 /></switch>'],
['switch unknown child','<switch id=a><foo><rect width=3 height=3 /></foo><title>t</title><rect id=b width=10 height=10 /></switch>'],
['switch display none','<switch id=a><rect id=b display=none width=10 height=10 /><rect id=c width=50 height=50 /></switch>'],
['switch transform','<switch id=a transform="translate(20 20)" opacity=.5><rect id=b width=10 height=10 /></switch>'],
['language outside switch','<g id=a><rect id=b width=10 height=10 systemLanguage="xx" /><rect id=c width=50 height=50 requiredExtensions="q"/></g>'],
['switch none','<switch id=a><rect id=b width=10 height=10 systemLanguage="xx" /></switch>'],
['css r','<circle id=a cx=10 cy=10 r=5 style="r:20px;cx:50px;cy:30px"/>'],
['css rect','<rect id=a width=5 height=5 style="x:10px;y:20px;width:50%;height:25%;rx:5px"/>'],
['css rect auto','<rect id=a width=50 height=50 rx=10 style="width:auto;rx:auto"/>'],
['css ellipse','<ellipse id=a cx=50 cy=50 rx=10 ry=20 style="rx:30px"/>'],
['css d','<path id=a d="M0 0H10V10" style="d:path(&quot;M10 10H60V40&quot;)"/>'],
['css d none','<path id=a d="M0 0H10V10" style="d:none"/>'],
['css line','<line id=a x1=0 y1=0 x2=10 y2=10 style="x2:50px"/>'],
['css r calc','<circle id=a r=5 style="r:calc(10px + 5%);cx:2em"/>'],
['css x on use','<rect id=b width=10 height=10 /><use id=a href="#b" x=10 y=30 style="x:50px"/>'],
['css x inherit','<g style="x:50px"><rect id=a x=5 width=10 height=10 style="x:inherit"/><rect id=b x=5 width=10 height=10 style="x:initial"/></g>'],
['transform-box fill','<rect id=a x=50 y=40 width=40 height=20 style="transform-box:fill-box;transform-origin:center;transform:rotate(90deg)"/>'],
['transform-box view','<rect id=a x=50 y=40 width=40 height=20 style="transform-box:view-box;transform-origin:center;transform:rotate(90deg)"/>'],
['transform-box stroke','<rect id=a x=50 y=40 width=40 height=20 stroke=red stroke-width=10 style="transform-box:stroke-box;transform-origin:0 0;transform:scale(2)"/>'],
['transform-box border','<rect id=a x=50 y=40 width=40 height=20 stroke=red stroke-width=10 style="transform-box:border-box;transform-origin:0 0;transform:scale(2)"/>'],
['transform-box content','<rect id=a x=50 y=40 width=40 height=20 stroke=red stroke-width=10 style="transform-box:content-box;transform-origin:0 0;transform:scale(2)"/>'],
['transform-box g','<g id=a style="transform-box:fill-box;transform-origin:100% 100%;transform:scale(2)"><rect id=b x=50 y=40 width=40 height=20 /><circle cx=20 cy=20 r=5 /></g>'],
['transform-box percent','<rect id=a x=50 y=40 width=40 height=20 style="transform-box:fill-box;transform:translate(50%,100%)"/>'],
['transform percent view','<rect id=a x=50 y=40 width=40 height=20 style="transform:translate(50%,50%)"/>'],
];
const IMG="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='40' height='20'%3E%3Crect width='40' height='20' fill='teal'/%3E%3C/svg%3E";
const props=['x','y','width','height','r','cx','cy','rx','ry','d'];
return (async()=>{
for(const [name,svg] of cases){
  host.innerHTML='<svg id=o width=200 height=100 style="display:block">'+svg.replace(/IMG/g,IMG)+'</svg>';
  if(svg.includes('<image')) await new Promise(f=>setTimeout(f,60));
  const o=host.querySelector('#o').getBoundingClientRect();
  const l=[];
  for(const id of ['a','b','c','d']){
    const e=host.querySelector('#'+id); if(!e) continue;
    let bb='-'; try{bb=e.getBBox?box(e.getBBox()):'-'}catch(x){bb='throws '+x.name}
    const c=e.getBoundingClientRect(); const cs=getComputedStyle(e);
    l.push(id+': bbox '+bb+', rect '+box({x:c.x-o.x,y:c.y-o.y,width:c.width,height:c.height})+', cs '+props.map(p=>p+' '+cs[p].replace(/(\d+\.\d\d\d)\d+/g,'$1')).join(' ')+(e.offsetWidth!==undefined?', offset '+[e.offsetLeft,e.offsetTop,e.offsetWidth,e.offsetHeight,e.offsetParent&&(e.offsetParent.id||e.offsetParent.localName)].join(' '):''));
  }
  const at=(x,y)=>{const e=document.elementFromPoint(o.x+x+1,o.y+y+1);return e?(e.id||e.localName):'null'};
  l.push('hits '+[[5,5],[25,15],[45,25],[70,45],[95,55],[120,30],[150,80],[60,95]].map(p=>at(...p)).join(' '));
  l.push('svg bbox '+box(host.querySelector('#o').getBBox()));
  out.push(name+' = '+l.join(' | '));
}
// Text: what a condition leaves out takes no width.
const width=t=>{host.innerHTML='<svg width=200 height=100><text y=30>'+t+'</text></svg>'; return host.querySelector('text').getBBox().width};
const whole=width('ACE'), all=width('ABBBCE');
for(const t of ['A<tspan systemLanguage=xx>BBB</tspan>CE','A<tspan systemLanguage=en>BBB</tspan>CE','A<a systemLanguage=xx href=x>BBB</a>CE','A<tspan>C<tspan requiredExtensions=x>BBB</tspan></tspan>E','A<tspan systemLanguage=xx>B<tspan systemLanguage=en>BB</tspan></tspan>CE']){
  const w=width(t); out.push('text '+t+' = '+(Math.abs(w-whole)<0.1?'left out':Math.abs(w-all)<0.1?'drawn':'other'));
}
return out.join('\n');
})();
})()
