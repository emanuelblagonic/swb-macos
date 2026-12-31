// The interaction properties, focus and `:modal` of dialogs that leave.

(async()=>{const out=[],$=i=>document.getElementById(i),d=$('d'),p=$('p');
const seek=t=>document.getAnimations().forEach(a=>{a.pause();a.currentTime=t});
const show=(n,e)=>{const c=getComputedStyle(e);const f=e.firstElementChild;let foc='-';if(f){f.focus();foc=document.activeElement===f;f.blur()}out.push(n+' = '+[c.pointerEvents,c.interactivity,c.userSelect,'focus '+foc,document.elementsFromPoint(20,20).includes(e)].join(' | '))};
p.innerHTML='<button>x</button>';
d.showModal();seek(10000);show('open',d);d.close();seek(4000);show('closing',d);
d.show();seek(10000);show('open non-modal',d);d.close();seek(4000);show('closing non-modal',d);
d.open=true;seek(10000);show('open attribute',d);d.open=false;seek(4000);show('closing attribute',d);
p.showPopover();seek(10000);show('popover',p);p.hidePopover();seek(4000);show('popover leaves',p);p.remove();
d.style.transitionProperty='display,opacity';d.showModal();seek(10000);d.close();seek(4000);show('closing without overlay',d);
d.style.display='block';d.getAnimations().forEach(a=>a.finish());show('closed with display',d);
$('w').append(p);p.style.display='block';show('popover with display',p);
d.style.pointerEvents='auto';show('closed with pointer-events',d);
return out.join('\n')})()
