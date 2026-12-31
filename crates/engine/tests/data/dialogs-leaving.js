// Dialogs and popovers that enter and leave: geometry, `overlay`, backdrop, hit test.

(async()=>{const out=[],$=i=>document.getElementById(i),d=$('d'),p=$('p');
const at=(x,y)=>document.elementsFromPoint(x,y).map(e=>e.id||e.localName).join('>');
const rect=e=>{const r=e.getBoundingClientRect();return [r.x,r.y,r.width,r.height].join()};
const seek=t=>document.getAnimations().forEach(a=>{a.pause();a.currentTime=t});
const show=(n,e)=>{const c=getComputedStyle(e),b=getComputedStyle(e,'::backdrop');out.push(n+' = '+[rect(e),c.overlay,c.display,(+c.opacity).toFixed(2),'backdrop '+b.display+' '+b.overlay+' '+(+b.opacity).toFixed(2),e.matches(':modal'),e.matches(':popover-open'),at(20,20),at(120,60),at(350,350)].join(' | '))};
const list=n=>out.push(n+' = '+document.getAnimations().map(a=>a.effect.target.id+(a.effect.pseudoElement||'')+' '+a.transitionProperty).join(', '));
show('closed',d);d.showModal();list('opens');seek(5000);show('opens in the middle',d);seek(10000);show('open',d);
d.close();list('closes');seek(4000);show('closes in the middle',d);
document.body.append($('over'));show('sibling moved',d);
d.showModal();list('opens again');seek(5000);show('open again',d);seek(10000);d.close();seek(9999);show('closes at the end',d);seek(10000);show('closed again',d);
p.showPopover();seek(10000);show('popover',p);p.hidePopover();seek(3000);show('popover leaves',p);
d.showModal();seek(10000);show('dialog above',d);show('popover below',p);d.close();seek(2000);show('both leave',d);show('both leave, popover',p);
p.remove();list('popover removed');show('dialog stays',d);$('w').append(p);list('popover back');show('popover back',p);
d.style.transition='none';show('no transition',d);
return out.join('\n')})()
