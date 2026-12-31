// `focus()` in elements that were just hidden or closed.

(async()=>{const out=[],$=i=>document.getElementById(i),t=$('t'),b=$('b'),d=$('d'),e=$('e');
const foc=x=>{x.focus();const r=document.activeElement===x;x.blur();return r};
const line=(n,x)=>out.push(n+' = '+foc(x)+' '+x.offsetWidth+' '+document.getAnimations().length);
line('shown',b);t.className='h';line('hidden',b);t.className='';t.offsetWidth;t.className='h';t.offsetWidth;line('hidden, read',b);t.className='';line('back',b);
d.showModal();line('open',e);line('outside',b);document.getAnimations().forEach(a=>a.finish());d.close();line('closed',e);d.showModal();d.offsetWidth;document.getAnimations().forEach(a=>{a.pause();a.currentTime=5000});d.close();line('closed at once',e);line('outside',b);
d.showModal();document.getAnimations().forEach(a=>{a.pause();a.currentTime=10000});d.close();document.getAnimations().forEach(a=>{a.pause();a.currentTime=4000});getComputedStyle(d).pointerEvents;line('closed, computed',e);
return out.join('\n')})()
