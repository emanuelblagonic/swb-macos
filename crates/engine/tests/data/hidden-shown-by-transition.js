// Elements that only a transition of `display` shows are inert.

(async()=>{const out=[],root=document.getElementById('root');
const run=(n,html,f,t=4000)=>{root.innerHTML=html;document.body.offsetWidth;const e=document.getElementById('a');if(f)f(e);document.body.offsetWidth;document.getAnimations().forEach(a=>{a.pause();a.currentTime=t});const b=e.querySelector('button')||e;let foc='-';if(b){b.focus();foc=document.activeElement===b;b.blur()}
const s=getSelection();s.selectAllChildren(document.body);out.push(n+' = '+[getComputedStyle(e).display,'focus '+foc,'hit '+document.elementsFromPoint(5,5).map(e=>e.id||e.localName).join('>'),'find '+JSON.stringify(s.toString()),'text '+JSON.stringify(e.innerText)].join(' | '))};
const B='<button>x</button>';
run('div',`<div id=a class=t>${B}</div>`);
run('div leaves',`<div id=a class=t>${B}</div>`,e=>e.classList.add('h'));
run('div leaves, inside',`<div class=t><div id=a>${B}</div></div>`,e=>e.parentNode.classList.add('h'));
run('div animated from none',`<div id=a class="t h k">${B}</div>`);
run('dialog animated',`<dialog id=a class="k" style="margin:0;border:0;padding:0">${B}</dialog>`);
run('popover animated',`<div popover id=a class="k" style="margin:0;border:0;padding:0;inset:0 auto auto 0">${B}</div>`);
run('dialog leaves',`<dialog id=a open class="t" style="margin:0;border:0;padding:0">${B}</dialog>`,e=>e.open=false);
run('dialog hidden by a class',`<dialog id=a open class="t" style="margin:0;border:0;padding:0">${B}</dialog>`,e=>e.classList.add('h'));
run('details',`<details open class=t><summary>s</summary><div id=a>${B}</div></details>`,e=>e.parentNode.open=false);
run('hidden attribute',`<div id=a class=t>${B}</div>`,e=>e.hidden=true);
run('dialog leaves, 0',`<dialog id=a open class="t" style="margin:0;border:0;padding:0">${B}</dialog>`,e=>e.open=false,0);
return out.join('\n')})()
