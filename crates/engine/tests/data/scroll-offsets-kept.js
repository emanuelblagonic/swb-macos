// The scroll offset of an element that is hidden, shown, shortened and removed.
(async()=>{const out=[],raf=()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
const root=document.getElementById('root');
const fresh=()=>{root.innerHTML='<div id=o><div id=s class=s><div style="height:500px"></div></div></div>'; const s=document.getElementById('s'); s.scrollTop=95; return s};
for(const [n,off] of [['display','display:none'],['overflow','overflow:visible'],['hidden','overflow:hidden'],['clip','overflow:clip'],['contents','display:contents']]){
 const s=fresh(); await raf(); s.style.cssText=off; const x=[s.scrollTop]; await raf(); x.push(s.scrollTop); s.scrollTop=30; x.push(s.scrollTop); s.style.cssText=''; x.push(s.scrollTop); await raf(); x.push(s.scrollTop); out.push(n+' = '+x)}
{const s=fresh(),o=s.parentNode; await raf(); o.style.display='none'; await raf(); out.push('parent hidden = '+s.scrollTop); const seen=[]; s.onscroll=()=>seen.push(s.scrollTop); o.style.display=''; await raf(); out.push('parent shown = '+s.scrollTop+', events '+seen.length);
 o.style.display='none'; await raf(); s.firstChild.style.height='150px'; o.style.display=''; out.push('shorter = '+s.scrollTop); s.firstChild.style.height='500px'; await raf(); out.push('longer again = '+s.scrollTop);}
{const s=fresh(),o=s.parentNode; await raf(); s.remove(); await raf(); o.append(s); await raf(); out.push('removed and back = '+s.scrollTop);}
{const s=fresh(),o=s.parentNode; await raf(); s.style.display='none'; await raf(); s.remove(); await raf(); s.style.display=''; o.append(s); await raf(); out.push('removed while hidden = '+s.scrollTop);}
return out.join('\n')})()
