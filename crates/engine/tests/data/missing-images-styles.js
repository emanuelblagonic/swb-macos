// More boxes of images that failed to load.
(async () => { const out=[], r=document.getElementById('r');
const f=v=>+v.toFixed(2);
const T=async(name,html,css)=>{ const d=document.createElement('div'); d.style.cssText='width:300px;'+(css||''); d.innerHTML=html; r.append(d); const im=d.querySelector('img,input,object'); if(im&&im.tagName=='IMG'&&!im.complete) await new Promise(k=>{im.onerror=k;im.onload=k;setTimeout(k,500)}); else await new Promise(k=>setTimeout(k,30)); const q=im.getBoundingClientRect(), o=d.getBoundingClientRect(), s=getComputedStyle(im); out.push(name+' = '+[q.left-o.left,q.top-o.top,q.width,q.height].map(f).join(' ')+' | line '+f(o.height)+' | '+s.display+' '+s.width+' '+s.height); d.remove(); };
const B='x-none:1', A='alt="A picture"', N='';
for (const [n,a] of [['alt',A],['noalt',N]]) {
  for (const [s,c] of Object.entries({f8:'font-size:8px;line-height:9px',f10:'font-size:10px;line-height:12px',f30:'font-size:30px;line-height:34px',lh30:'line-height:30px',lh10:'line-height:10px',lh0:'line-height:0',times:'font:16px Times',right:'text-align:right',center:'text-align:center',rtl:'direction:rtl',nowrap:'white-space:nowrap',pre:'white-space:pre',ls:'letter-spacing:3px',upper:'text-transform:uppercase',ti:'text-indent:30px',bold:'font-weight:bold',narrow:'width:40px',narrow20:'width:20px',narrow5:'width:5px',wb:'width:40px;word-break:break-all'})) await T(n+' '+s,`a <img src="${B}" ${a}> b`,c);
  for (const [s,c] of Object.entries({top:'vertical-align:top',middle:'vertical-align:middle',bottom:'vertical-align:bottom',margin:'margin:5px',pad:'padding:10px',ovis:'overflow:visible',ohid:'overflow:hidden',minw:'min-width:120px',minh:'min-height:60px',maxw:'max-width:30px',maxh:'max-height:10px',both:'width:100px;height:60px',wauto:'width:auto;height:60px',pctpct:'width:50%;height:50%',mincontent:'width:min-content;height:min-content',cover:'width:100px;height:60px;object-fit:cover',blockboth:'display:block;width:100px;height:60px',blockw:'display:block;width:100px',blockh:'display:block;height:60px',dif:'display:inline-flex',table:'display:table',none:'display:none',contents:'display:contents',grid:'display:grid;width:100px;height:60px',ibboth:'display:inline-block;width:100px;height:60px',absboth:'position:absolute;width:100px;height:60px',absinset:'position:absolute;inset:0',color:'color:red',bg:'background:red',bs:'box-sizing:border-box;width:100px;height:60px;padding:10px;border:1px solid'})) await T(n+' css '+s,`a <img src="${B}" ${a} style="${c}"> b`);
  await T(n+' wrapper',`<div style="height:60px;width:100px"><img src="${B}" ${a} style="width:100%;height:100%"></div>`);
  await T(n+' data','<img src="data:image/png;base64,AAAA" '+a+'>');
  await T(n+' datawh','<img src="data:image/png;base64,AAAA" width=100 height=50 '+a+'>');
  await T(n+' srcset',`<img srcset="${B} 2x" ${a}>`);
  await T(n+' picture',`<picture><source srcset="${B}"><img ${a}></picture>`);
  await T(n+' input',`a <input type=image src="${B}" ${a}> b`);
  await T(n+' input nosrc',`a <input type=image ${a}> b`);
  await T(n+' input wh',`a <input type=image src="${B}" ${a} width=100 height=50> b`);
  await T(n+' input value',`a <input type=image src="${B}" ${a} value=Val> b`);
  await T(n+' object',`a <object data="${B}" ${a}>fallback</object> b`);
  await T(n+' a',`<a href=x>a <img src="${B}" ${a}> b</a>`);
  await T(n+' hspace',`a <img src="${B}" ${a} hspace=5 vspace=5 border=2> b`);
}
for (const t of ['&nbsp;','a','&#10;','a&#10;b','a  b','  a  ','&lt;b&gt;','šđčćž','漢字','x'.repeat(50),'.','-']) await T('text '+t,`a <img src="${B}" alt="${t}"> b`);
const st=document.createElement('style'); st.textContent='.p::before{content:"before "}.p::after{content:"after";display:block}.q::after{content:"x";position:absolute;inset:0;background:red}.q{position:relative}'; document.head.append(st);
await T('pseudo alt',`a <img class=p src="${B}" ${A}> b`); await T('pseudo noalt',`a <img class=p src="${B}"> b`); await T('pseudo noalt wh',`a <img class=p src="${B}" width=100 height=50> b`); await T('pseudo empty',`a <img class=p src="${B}" alt> b`); await T('pseudo q',`a <img class=q src="${B}" ${A}> b`);
const d=document.createElement('div'); d.innerHTML=`a <img src="${B}" ${A}> b`; r.append(d); const im=d.querySelector('img'); await new Promise(k=>setTimeout(k,100)); const w=()=>f(im.getBoundingClientRect().width)+'x'+f(im.getBoundingClientRect().height);
out.push('innerText = '+d.innerText+' | '+d.textContent+' | '+im.childNodes.length+' '+w()); im.alt='Another text here'; out.push('alt set = '+w()); im.removeAttribute('alt'); out.push('alt removed = '+w()); im.alt=''; out.push('alt empty = '+w()); im.title='t'; out.push('title = '+w()); im.removeAttribute('alt'); out.push('title alone = '+w()); im.alt='abc'; im.src='data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7'; out.push('loading = '+w()); await new Promise(k=>{im.onload=k;setTimeout(k,300)}); out.push('loaded = '+w()); im.src=B; out.push('broken again sync = '+w()); await new Promise(k=>{im.onerror=k;setTimeout(k,300)}); out.push('broken again = '+w()); im.removeAttribute('src'); out.push('src removed = '+w()); await new Promise(k=>setTimeout(k,50)); out.push('src removed later = '+w());
const s=getSelection(); s.selectAllChildren(d); out.push('sel = '+s.toString()); const q=im.getBoundingClientRect(); const h=document.elementFromPoint(q.left+20,q.top+5); out.push('hit = '+(h&&h.tagName)); const cp=document.caretRangeFromPoint(q.left+20,q.top+5); out.push('caret = '+(cp&&cp.startContainer.nodeName+' '+cp.startOffset)); d.remove();
const n=new Image(); n.alt='New'; r.append(n); out.push('new = '+f(n.getBoundingClientRect().width)); n.remove();
return out.join('\n'); })()
