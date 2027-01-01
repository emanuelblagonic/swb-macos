// What events find of an `image` element of SVG, and its sizes.
(async()=>{
const out=[]; const s=document.getElementById('s'); const sleep=ms=>new Promise(f=>setTimeout(f,ms));
const img=(a,c)=>"data:image/svg+xml,"+encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' ${a}>${c}</svg>`);
const half=img("width='40' height='20'","<rect width='10' height='20' fill='teal'/>");
async function hit(name,attrs,href=half){ s.innerHTML=`<image id=a x=10 y=10 width=80 height=80 ${attrs} href="${href}"/>`; await sleep(25);
  const at=(x,y)=>document.elementFromPoint(x,y).id; out.push(name+' = '+[at(15,35),at(70,40),at(15,15),at(9,9),at(95,50)].join(' ')); }
await hit('plain',''); await hit('fill none','fill=none'); await hit('fill and stroke none','fill=none stroke=none');
await hit('stroked','stroke=red stroke-width=20');
for(const v of ['none','auto','visiblePainted','visibleFill','visibleStroke','visible','painted','fill','stroke','all','bounding-box']) { await hit(v,`pointer-events=${v}`); await hit(v+' hidden',`pointer-events=${v} visibility=hidden`); await hit(v+' no paint',`pointer-events=${v} fill=none`); }
await hit('opacity 0','opacity=0'); await hit('broken','','data:,'); await hit('broken no paint','fill=none','data:,'); await hit('transparent',"",img("width='40' height='20'",""));
await hit('clip','style="clip-path:circle(10px at 20px 20px)"'); await hit('display none','display=none');
const size=async(name,attrs,href)=>{ s.innerHTML=`<image id=a ${attrs} href="${href}"/>`; await sleep(25); const b=document.getElementById('a').getBBox(); const q=document.getElementById('a').getBoundingClientRect(); out.push(name+' = '+[b.x,b.y,b.width,b.height].map(v=>+v.toFixed(3)).join(' ')+' | '+[q.x,q.y,q.width,q.height].map(v=>+v.toFixed(3)).join(' ')); };
const kinds={sized:"width='40' height='20'",ratio:"viewBox='0 0 40 20'",width:"width='40'",height:"height='20'",'width ratio':"width='40' viewBox='0 0 10 20'",'height ratio':"height='20' viewBox='0 0 10 20'",none:"",percent:"width='50%' height='50%'",'percent ratio':"width='50%' height='50%' viewBox='0 0 10 20'",zero:"width='0' height='20'",par:"viewBox='0 0 40 20' preserveAspectRatio='none'"};
for(const k in kinds) for(const a of ['','width=60','height=60','width=60 height=30','width=auto height=30','width=50%']) await size(k+' | '+a,a,img(kinds[k],"<rect width='100%' height='100%' fill='teal'/>"));
for(const st of ['width:min-content','width:max-content;height:10px','width:fit-content','width:stretch','width:calc(10px + 10%)','width:-5px','aspect-ratio:1;width:50px','aspect-ratio:1;height:50px','min-width:100px','max-width:10px','object-fit:cover;width:60px;height:60px','width:0;height:20px','height:0','padding:10px;border:5px solid red','box-sizing:border-box;width:60px;padding:10px','zoom:2','contain:size','contain:size;contain-intrinsic-size:30px 15px']) await size('css '+st,`style="${st}"`,img(kinds.sized,''));
await size('broken auto','','data:,'); await size('broken sized','width=60 height=30','data:,'); await size('broken width','width=60','data:,');
await size('wide viewBox','width=60 height=30 preserveAspectRatio="xMidYMid slice"',img(kinds.sized,''));
return out.join('\n');
})()
