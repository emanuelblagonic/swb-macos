// Which animations of `display` show an element that is `display: none`.

(async()=>{const out=[],root=document.getElementById('root');
const show=e=>{const l=document.getAnimations();return [getComputedStyle(e).display,getComputedStyle(e).opacity,e.offsetHeight,l.length,l.map(a=>a.animationName||'script').join()].join(' ')};
const frames=()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
const run=async(n,cls,...f)=>{root.innerHTML=`<div id=a class="${cls}">x</div>`;const e=document.getElementById('a'),o=[show(e)];for(const g of f){g(e);o.push(show(e));await frames();o.push('later '+show(e))}out.push(n+' = '+o.join(' | '))};
await run('hidden','h b');await run('hidden, opacity','h o');await run('hidden, both','h bo');
await run('hides','b',e=>e.classList.add('h'));await run('hides, opacity','o',e=>e.classList.add('h'));await run('hides, both','bo',e=>e.classList.add('h'),e=>e.classList.remove('h'));
await run('hidden, then the animation','h',e=>e.classList.add('b'));await run('shown, then both','',e=>e.classList.add('h','b'));
await run('hidden, script','h',e=>{e.animate([{display:'block'},{display:'block'}],9000)});
await run('hidden by style','b',e=>e.style.display='none');
await run('hidden, forwards','f',e=>e.classList.add('h'),e=>{e.getAnimations()[0]&&e.getAnimations()[0].finish()});
return out.join('\n')})()
