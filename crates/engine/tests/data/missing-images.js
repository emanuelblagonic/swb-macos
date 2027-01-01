// Boxes of images that failed to load.
(async () => { const out=[], r=document.getElementById('r');
const f=v=>+v.toFixed(2);
const T=async(name,html,css)=>{ const d=document.createElement('div'); d.style.cssText='width:300px;'+(css||''); d.innerHTML=html; r.append(d); const im=d.querySelector('img,input,object'); if(im&&im.tagName=='IMG'&&im.getAttribute('src')!==null&&im.getAttribute('src')!==''&&!im.complete) await new Promise(k=>{im.onerror=k;im.onload=k;setTimeout(k,500)}); const q=im.getBoundingClientRect(), o=d.getBoundingClientRect(), s=getComputedStyle(im); out.push(name+' = '+[q.left-o.left,q.top-o.top,q.width,q.height].map(f).join(' ')+' | line '+f(o.height)+' | '+s.display+' '+s.width+' '+s.height+' '+s.overflow+' | '+[im.width,im.height,im.naturalWidth,im.naturalHeight,im.complete].join(' ')); d.remove(); };
const B='x-none:1';
for (const [n,a] of Object.entries({noalt:'',empty:'alt=""',space:'alt=" "',alt:'alt="A picture"',long:'alt="A long text about a picture that does not fit in one line of the block"',title:'title="Title"',titlealt:'title="Title" alt=""'})) {
  await T(n,`a <img src="${B}" ${a}> b`);
  await T(n+' nosrc',`a <img ${a}> b`);
  await T(n+' emptysrc',`a <img src="" ${a}> b`);
  await T(n+' wh',`a <img src="${B}" ${a} width=100 height=50> b`);
  await T(n+' wh css',`a <img src="${B}" ${a} style="width:100px;height:50px"> b`);
  await T(n+' w',`a <img src="${B}" ${a} width=100> b`);
  await T(n+' h',`a <img src="${B}" ${a} height=50> b`);
  await T(n+' w css',`a <img src="${B}" ${a} style="width:100px"> b`);
  await T(n+' small',`a <img src="${B}" ${a} width=10 height=10> b`);
  await T(n+' small2',`a <img src="${B}" ${a} width=20 height=20> b`);
  await T(n+' block',`<img src="${B}" ${a} style="display:block">`);
  await T(n+' ib',`a <img src="${B}" ${a} style="display:inline-block"> b`);
  await T(n+' border',`a <img src="${B}" ${a} style="border:2px solid;padding:3px"> b`);
  await T(n+' maxw',`a <img src="${B}" ${a} style="max-width:100%;height:auto"> b`);
  await T(n+' pct',`a <img src="${B}" ${a} style="width:100%"> b`);
  await T(n+' flex',`<img src="${B}" ${a}>`,'display:flex');
  await T(n+' float',`<img src="${B}" ${a} style="float:left">`);
  await T(n+' abs',`<img src="${B}" ${a} style="position:absolute">`);
  await T(n+' ratio',`a <img src="${B}" ${a} style="aspect-ratio:2;width:80px"> b`);
}
return out.join('\n'); })()
