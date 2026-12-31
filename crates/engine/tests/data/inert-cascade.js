// `inert` against author styles, in SVG, shadow trees and modal dialogs.

(async()=>{const out=[],root=document.getElementById('root');
const probe=n=>{const e=document.getElementById('a')||root.firstElementChild.shadowRoot.getElementById('a');let foc='-';const b=e.matches('button,input,a')?e:e.querySelector('button,input,a');if(b){b.focus();foc=b.matches(':focus');b.blur()}
const s=getSelection();s.selectAllChildren(document.body);const c=getComputedStyle(e);out.push(n+' = '+['focus '+foc,'hit '+document.elementsFromPoint(5,5).map(e=>e.id||e.localName).join('>'),'find '+JSON.stringify(s.toString()),c.interactivity,getComputedStyle(e,'::before').interactivity,getComputedStyle(e,'::backdrop').interactivity].join(' | '))};
const run=async(n,html,f)=>{root.innerHTML=html;document.body.offsetWidth;const e=document.getElementById('a');if(f)await f(e);probe(n)};
const B='<button>x</button>';
await run('attribute and style',`<div id=a inert style="interactivity:auto">${B}</div>`);
await run('attribute and important',`<div id=a inert style="interactivity:auto!important">${B}</div>`);
await run('attribute and rule',`<div id=a inert class=au>${B}</div>`);
await run('attribute on svg child',`<div><svg><g inert><rect id=a width=9 height=9 /></g></svg></div>`);
await run('popover in inert',`<div inert><div id=a popover style="margin:0;border:0;padding:0;inset:0 auto auto 0">${B}</div></div>`,e=>e.showPopover());
await run('dialog as popover in inert',`<div inert><dialog id=a popover>${B}</dialog></div>`,e=>e.showPopover());
await run('modal in inert modal',`<dialog inert><dialog id=a>${B}</dialog></dialog>`,e=>{e.parentNode.showModal();e.showModal()});
await run('modal in inert, own style',`<div inert><dialog id=a style="interactivity:inert">${B}</dialog></div>`,e=>e.showModal());
await run('modal in style',`<div style="interactivity:inert"><dialog id=a>${B}</dialog></div>`,e=>e.showModal());
await run('outside a modal',`<div><div id=a class=au>${B}</div><dialog id=d>y</dialog></div>`,e=>document.getElementById('d').showModal());
await run('slotted',`<div id=h><div id=a>${B}</div></div>`,e=>{e.parentNode.attachShadow({mode:'open'}).innerHTML='<div inert><slot></slot></div>'});
await run('host',`<div id=h inert></div>`,e=>{document.getElementById('h').attachShadow({mode:'open'}).innerHTML='<div id=a><button>x</button></div>'});
await run('inherit',`<div inert><div class=au><div id=a style="interactivity:inherit">${B}</div></div></div>`);
await run('initial',`<div inert><div id=a style="interactivity:initial">${B}</div></div>`);
await run('unset',`<div inert><div id=a style="interactivity:unset">${B}</div></div>`);
await run('invalid',`<div id=a style="interactivity:none">${B}</div>`);
await run('display contents',`<div inert style="display:contents"><div id=a>${B}</div></div>`);
await run('label',`<div><label><span id=a>t</span><input type=checkbox inert></label></div>`);
await run('link',`<div><a id=a href="#x" inert>t</a></div>`);
await run('input',`<div><input id=a inert value=v></div>`);
await run('div tabindex',`<div><div id=a inert tabindex=0>t</div></div>`);
await run('frame',`<div><iframe id=a inert srcdoc="<button>i</button>"></iframe></div>`,async e=>{await new Promise(r=>e.onload=r)});
const st=document.createElement('style');st.textContent='#a{animation:k 1s paused;transition:interactivity 1s} @keyframes k{from,to{interactivity:inert}} #t{transition:interactivity 1s allow-discrete}';document.head.append(st);
await run('animation',`<div id=a>${B}</div>`);st.textContent='';
out.push('supports = '+[CSS.supports('interactivity','inert'),CSS.supports('interactivity','auto'),CSS.supports('interactivity','none'),'interactivity' in document.body.style].join());
root.innerHTML='<div inert><button id=a>x</button></div>';let n=0;const a=document.getElementById('a');a.onclick=()=>n++;a.click();out.push('click() = '+n);
a.parentNode.inert=false;a.focus();out.push('focused = '+(document.activeElement===a));a.parentNode.inert=true;out.push('then = '+(document.activeElement===a));a.offsetWidth;out.push('after a read = '+(document.activeElement===a));await new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));out.push('later = '+(document.activeElement===a));
root.innerHTML='<div inert autofocus tabindex=0></div><input id=b inert autofocus><dialog id=d><button inert>n</button><button id=y>y</button></dialog>';document.getElementById('d').showModal();out.push('dialog focus = '+document.activeElement.id);
root.innerHTML='<form><input name=q required inert><input name=r value=1 inert></form>';const f=root.firstChild;out.push('form = '+f.checkValidity()+' '+[...new FormData(f)].join('/')+' '+f.elements[0].willValidate);
return out.join('\n')})()
