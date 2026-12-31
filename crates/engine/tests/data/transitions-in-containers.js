// Transitions of elements in query containers (ADR 0211).

(async()=>{const out=[],st=document.getElementById('st'),root=document.getElementById('root');
const list=()=>{const l=document.getAnimations();const o=l.map(a=>{const k=a.effect.getKeyframes(),p=a.transitionProperty;const f=x=>x[p.replace(/-(.)/g,(m,c)=>c.toUpperCase())];return a.effect.target.id+(a.effect.pseudoElement||'')+' '+p+' '+f(k[0])+'>'+f(k[1])});l.forEach(a=>a.cancel());return o.sort().join(', ')||'-'};
const run=(n,css,html,acts)=>{st.textContent='#r{container-type:inline-size;width:300px}#r.w{width:500px}#a{transition:all 1s;opacity:1;height:10px}'+css;root.innerHTML='';document.body.offsetWidth;list();root.innerHTML=html||'<div id=r><div id=a></div></div>';document.body.offsetWidth;const o=[list()];for(const f of acts||[]){f(document.getElementById('a'),document.getElementById('r'));document.body.offsetWidth;o.push(list())}out.push(n+' = '+o.join(' | '))};
const C='@container (min-width:200px)';
run('inserted',C+'{#a{height:20px}}');
run('inserted wide later','@container (min-width:400px){#a{height:20px}}','',[(a,r)=>r.className='w',(a,r)=>r.className='']);
run('starting in query','@container (min-width:400px){#a{height:20px;@starting-style{opacity:0}}}','',[(a,r)=>r.className='w',a=>a.style.display='none',a=>a.style.display='']);
run('units','#a{width:50cqw}','',[(a,r)=>r.className='w']);
run('units starting','#a{width:50cqw;@starting-style{width:10cqw}}');
run('hidden by query',C+'{#a{display:none}}@container (min-width:400px){#a{display:block;height:20px;@starting-style{height:0}}}','',[(a,r)=>r.className='w',(a,r)=>r.className='']);
run('pseudo','#a::before{content:"x";transition:opacity 1s;opacity:.5}'+C+'{#a::before{opacity:1}}','',[(a,r)=>r.className='w']);
run('sibling appears',C+'{.q{height:20px;opacity:1;transition:all 1s;@starting-style{opacity:.5}}}','<div id=r><div id=a></div></div>',[(a,r)=>r.insertAdjacentHTML('beforeend','<p class=q id=b></p>'),(a,r)=>r.className='w']);
return out.join('\n')})()
