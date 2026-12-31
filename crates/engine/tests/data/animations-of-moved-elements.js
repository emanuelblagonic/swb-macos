// CSS animations and transitions of elements that leave the document and come back (ADR 0211).

(async()=>{const out=[],$=i=>document.getElementById(i),p=$('p'),q=$('q'),a=$('a'),b=$('b'),c=$('c');
const all=x=>document.getAnimations().filter(n=>n.effect.target===x);
const show=x=>{const l=all(x);return l.length+' '+l.map(n=>(n.transitionProperty||n.animationName||n.id)+(n.effect.pseudoElement||'')+'@'+Math.round(n.currentTime/1000)).join()};
const seek=x=>all(x).forEach(n=>{n.pause();n.currentTime=5000});
seek(a);const old=all(a)[0];a.remove();out.push('removed = '+show(a)+', '+old.playState);
p.prepend(a);out.push('back = '+show(a)+', same '+(all(a)[0]===old)+', '+old.playState);
seek(a);a.remove();p.prepend(a);out.push('back without a read = '+show(a));
seek(a);q.append(a);out.push('moved = '+show(a));
seek(c);q.append(c);out.push('pseudo-element moved = '+show(c));
seek(c);p.append(q);out.push('parent moved = '+show(c));
b.className='x';show(b);seek(b);out.push('transition = '+show(b)+', '+getComputedStyle(b).opacity);
b.remove();p.append(b);out.push('transition back = '+show(b)+', '+getComputedStyle(b).opacity);
b.className='';b.remove();p.append(b);out.push('change and move = '+show(b)+', '+getComputedStyle(b).opacity);
b.className='x';q.append(b);out.push('change and move to another place = '+show(b)+', '+getComputedStyle(b).opacity);
b.className='';const s=b.animate([{left:'0px'},{left:'9px'}],{duration:9000,id:'script'});s.pause();s.currentTime=5000;p.append(b);out.push('animation of a script = '+show(b));
s.cancel();const st=getComputedStyle(b);st.opacity;b.className='x';st.opacity;seek(b);b.style.display='none';st.opacity;b.style.display='';out.push('hidden and shown = '+show(b)+', '+st.opacity);
b.className='';b.style.display='none';b.style.display='';out.push('hidden and shown without a read = '+show(b));
return out.join('\n')})()
