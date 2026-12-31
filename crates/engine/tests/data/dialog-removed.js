// The page is not inert after an open modal dialog leaves the document.

(async()=>{const out=[],root=document.getElementById('root');const hit=()=>document.elementsFromPoint(5,5).map(e=>e.id||e.localName).join('>');
for(const [n,f] of [['innerHTML',d=>root.innerHTML='<p id=p>x</p>'],['remove',d=>d.remove()],['close',d=>d.close()],['parent',d=>d.parentNode.remove()],['replace',d=>root.replaceChildren()],['textContent',d=>root.textContent='x']]){root.innerHTML='<div><dialog id=d>y</dialog></div>';const d=document.getElementById('d');d.showModal();const a=hit();f(d);out.push(n+' = '+a+' | '+hit())}
for(const v of ['text','none','all','contain','auto'])out.push('user-select '+v+' = '+(root.innerHTML=`<div style="user-select:${v}"><p id=p><b id=b>x</b></p></div>`,getComputedStyle(document.getElementById('p')).userSelect)+' '+getComputedStyle(document.getElementById('b')).userSelect);
return out.join('\n')})()
