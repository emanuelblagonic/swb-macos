// The same with style queries between the steps.

(async()=>{const out=[],root=document.getElementById('root');const hit=()=>document.elementsFromPoint(5,5).map(e=>e.id||e.localName).join('>');
const H='<div id=q>x</div>';
for(const [n,f,h] of [['plain',d=>{}],['plain again',d=>{}],['computed',d=>{getComputedStyle(d).color}],['width first',d=>{},1],['after a read',d=>{hit()}],['with a new dialog',d=>{hit()},'<div><dialog id=d open>x</dialog></div>'],['with a new dialog, no read',d=>{},'<div><dialog id=d open>x</dialog></div>'],['focus',d=>{d.firstElementChild.focus()}],['focus and blur',d=>{const b=d.firstElementChild;b.focus();b.blur()}],['focus, blur, hit',d=>{const b=d.firstElementChild;b.focus();b.blur();hit()}]]){root.innerHTML='<div><dialog id=d><button>x</button></dialog></div>';document.body.offsetWidth;const d=document.getElementById('d');d.showModal();f(d);root.innerHTML=typeof h=='string'?h:H;if(h===1)document.body.offsetWidth;out.push(n+' = '+hit());root.innerHTML=H;out.push('  then = '+hit());document.body.className=n[0];out.push('  then = '+hit())}
return out.join('\n')})()
