// Animated geometry (SMIL) against declarations: the computed value and the bounding box after 1 s of 2 s.
(()=>{
const C=[
['r plain','','<circle id=e r=10 cx=50 cy=50><animate attributeName=r from=10 to=30 dur=2s fill=freeze /></circle>','r'],
['r rule','#e{r:40px}','<circle id=e r=10 cx=50 cy=50><animate attributeName=r from=10 to=30 dur=2s fill=freeze /></circle>','r'],
['r important','#e{r:40px !important}','<circle id=e r=10 cx=50 cy=50><animate attributeName=r from=10 to=30 dur=2s fill=freeze /></circle>','r'],
['r to zero','','<circle id=e r=10 cx=50 cy=50><set attributeName=r to=0 dur=9s /></circle>','r'],
['r to foo','','<circle id=e r=10 cx=50 cy=50><set attributeName=r to=foo dur=9s /></circle>','r'],
['width negative','','<rect id=e width=10 height=10><set attributeName=width to=-5 dur=9s /></rect>','width'],
['width percent','','<rect id=e width=10 height=10><set attributeName=width to=50% dur=9s /></rect>','width'],
['width mixed','','<rect id=e width=10 height=10><animate attributeName=width from=10 to=50% dur=2s fill=freeze /></rect>','width'],
['x of use','','<defs><rect id=q width=10 height=10 /></defs><use id=e href=#q x=5><animate attributeName=x from=5 to=25 dur=2s fill=freeze /></use>','x'],
['x of use important','#e{x:70px!important}','<defs><rect id=q width=10 height=10 /></defs><use id=e href=#q x=5><animate attributeName=x from=5 to=25 dur=2s fill=freeze /></use>','x'],
['copy of an animated','','<rect id=q width=10 height=10><animate attributeName=width from=10 to=30 dur=2s fill=freeze /></rect><use id=e href=#q x=5 />','width'],
['copy important','#q{width:44px!important}','<rect id=q width=10 height=10><animate attributeName=width from=10 to=30 dur=2s fill=freeze /></rect><use id=e href=#q x=5 />','width'],
['rx auto','','<rect id=e width=40 height=40 ry=8><animate attributeName=rx from=0 to=10 dur=2s fill=freeze /></rect>','rx'],
['rx set auto','','<rect id=e width=40 height=40 rx=8><set attributeName=rx to=auto dur=9s /></rect>','rx'],
['em','#e{font-size:20px}','<rect id=e width=1em height=10><animate attributeName=width from=1em to=3em dur=2s fill=freeze /></rect>','width'],
['d plain','','<path id=e d="M0 0H10V10H0Z"><animate attributeName=d from="M0 0H10V10H0Z" to="M0 0H30V30H0Z" dur=2s fill=freeze /></path>','d'],
['d rule','#e{d:path("M0 0H50V50H0Z")}','<path id=e d="M0 0H10V10H0Z"><animate attributeName=d from="M0 0H10V10H0Z" to="M0 0H30V30H0Z" dur=2s fill=freeze /></path>','d'],
['d important','#e{d:path("M0 0H50V50H0Z")!important}','<path id=e d="M0 0H10V10H0Z"><animate attributeName=d from="M0 0H10V10H0Z" to="M0 0H30V30H0Z" dur=2s fill=freeze /></path>','d'],
['x of svg','','<svg id=e x=5 width=10 height=10><animate attributeName=x from=5 to=25 dur=2s fill=freeze /><rect width=10 height=10 /></svg>','x'],
['width of rect in calc','#e{width:calc(10px + 5%)}','<rect id=e width=10 height=10><animate attributeName=height from=10 to=20 dur=2s fill=freeze /></rect>','height'],
['by','','<rect id=e width=10 height=10><animate attributeName=width by=20 dur=2s fill=freeze /></rect>','width'],
['by on rule','#e{width:40px}','<rect id=e width=10 height=10><animate attributeName=width by=20 dur=2s fill=freeze /></rect>','width'],
];
let host=document.createElement('div'); document.body.append(host); let out=[];
for(const [n,css,svg,p] of C){
 host.innerHTML='<style>'+css+'</style><svg id=s width=200 height=100>'+svg+'</svg>';
 const s=host.querySelector("#s"), e=host.querySelector("#e"); e.getBBox(); s.pauseAnimations(); s.setCurrentTime(1);
 const v=getComputedStyle(e).getPropertyValue(p); const b=e.getBBox();
 out.push(n+' = '+v+' | '+[b.x,b.y,b.width,b.height].map(v=>Math.round(v*100)/100).join(' '));
}
// Copies of elements that are not rendered themselves: after 0.5 s, after 1 s, after scripts.
const AN='<animate attributeName=r from=10 to=30 dur=2s fill=freeze />', hidden=s=>'<g id=h style="display:none">'+s+'</g>';
const D=[
['copy of a hidden one',hidden('<circle id=q r=10>'+AN+'</circle>')+'<use id=e href=#q />'],
['copy of a hidden group',hidden('<g id=q><circle r=10>'+AN+'</circle></g>')+'<use id=e href=#q />'],
['copy of a symbol',hidden('<symbol id=q overflow=visible><circle r=10>'+AN+'</circle></symbol>')+'<use id=e href=#q />'],
['copy from defs','<defs><circle id=q r=10>'+AN+'</circle></defs><use id=e href=#q />'],
['copy of a hidden one, set by a script',hidden('<circle id=q r=10 />')+'<use id=e href=#q />',()=>q().setAttribute('r',25)],
['copy of a hidden one, styled by a script',hidden('<circle id=q r=10 />')+'<use id=e href=#q />',()=>{q().style.r='25px'}],
['copy of a hidden one, class above',hidden('<circle id=q r=10 />')+'<use id=e href=#q />',()=>{host.querySelector('#h').setAttribute('class','k')}],
['symbol with an animated width of the use',hidden('<symbol id=q viewBox="0 0 10 10"><rect width=10 height=10 /></symbol>')+'<use id=e href=#q width=10 height=10><animate attributeName=width from=10 to=50 dur=2s fill=freeze /><animate attributeName=height from=10 to=50 dur=2s fill=freeze /></use>'],
];
const q=()=>host.querySelector('#q');
for(const [n,svg,f] of D){
 host.innerHTML='<style>.k circle{r:25px}</style><svg id=s width=200 height=100>'+svg+'</svg>';
 const s=host.querySelector('#s'), e=host.querySelector('#e'), l=[];
 const note=()=>{const b=e.getBBox(); l.push([b.x,b.y,b.width,b.height].map(v=>Math.round(v*100)/100).join(' '))};
 note(); s.pauseAnimations();
 for(const t of [0.5,1]){ s.setCurrentTime(t); note(); }
 if(f){ f(); note(); }
 out.push(n+' = '+l.join(' | '));
}
host.remove(); return out.join('\n');
})()
