// The `inert` attribute and `interactivity`: focus, hit test, selection, computed values.

(async()=>{const out=[],root=document.getElementById('root');
const probe=n=>{const e=document.getElementById('a');let foc='-';const b=e.matches('button,input,a')?e:e.querySelector('button,input,a');if(b){b.focus();foc=document.activeElement===b;b.blur()}
const s=getSelection();s.selectAllChildren(document.body);const c=getComputedStyle(e);out.push(n+' = '+['focus '+foc,'hit '+document.elementsFromPoint(5,5).map(e=>e.id||e.localName).join('>'),'find '+JSON.stringify(s.toString()),'text '+JSON.stringify(e.innerText),c.pointerEvents,c.userSelect,c.interactivity,e.inert].join(' | '))};
const run=(n,html,f)=>{root.innerHTML=html;document.body.offsetWidth;const e=document.getElementById('a');if(f)f(e);probe(n)};
const B='<button>x</button>';
run('plain',`<div id=a>${B}</div>`);
run('inert',`<div id=a inert>${B}</div>`);
run('inert parent',`<div inert><div id=a>${B}</div></div>`);
run('inert, pointer-events',`<div inert><div id=a style="pointer-events:auto;user-select:text">${B}</div></div>`);
run('inert property',`<div id=a>${B}</div>`,e=>{e.inert=true});
run('inert removed',`<div id=a inert>${B}</div>`,e=>{e.inert=false});
run('modal in inert',`<div inert><dialog id=a>${B}</dialog></div>`,e=>e.showModal());
run('dialog in inert',`<div inert><dialog id=a open>${B}</dialog></div>`);
run('inert modal',`<div><dialog id=a inert>${B}</dialog></div>`,e=>e.showModal());
run('inert in modal',`<div><dialog>y<div id=a inert>${B}</div></dialog></div>`,e=>e.parentNode.showModal());
run('interactivity',`<div id=a style="interactivity:inert">${B}</div>`);
run('interactivity inside',`<div style="interactivity:inert"><div id=a style="interactivity:auto">${B}</div></div>`);
run('interactivity inside inert',`<div inert><div id=a style="interactivity:auto">${B}</div></div>`);
run('svg',`<svg id=a inert width=50 height=50><rect width=50 height=50 /></svg>`);
run('covered',`<div style="position:relative">${B}<div id=a inert style="position:absolute;inset:0"></div></div>`);
return out.join('\n')})()
