// Images of HTML whose source a script changes.
(async()=>{const out=[];const sleep=ms=>new Promise(f=>setTimeout(f,ms));
const img=(w,h)=>"data:image/svg+xml,"+encodeURIComponent(`<svg xmlns='http://www.w3.org/2000/svg' width='${w}' height='${h}'/>`);
const h=document.getElementById('h');const mk=()=>{const e=new Image();h.append(e);return e};const b=e=>{const r=e.getBoundingClientRect();return r.width+'x'+r.height+' '+e.complete+' '+e.naturalWidth};
let e=mk();e.src='data:,';await sleep(80);out.push('first broken = '+b(e));
e=mk();e.src=img(30,20);await sleep(80);e.src='data:,';await sleep(80);out.push('then broken = '+b(e));h.style.width='300px';await sleep(30);out.push('after relayout = '+b(e));
e=mk();e.src='data:image/png,x';await sleep(80);out.push('first broken png = '+b(e));
e=mk();e.alt='abc';e.src='data:,';await sleep(80);out.push('alt = '+(e.getBoundingClientRect().width>0));
e=mk();e.alt='';e.src='data:,';await sleep(80);out.push('empty alt = '+b(e));
e=mk();out.push('no src = '+b(e));
e=mk();e.src='';await sleep(80);out.push('empty src = '+b(e));
e=mk();e.src=img(30,20);await sleep(80);e.srcset='data:, 1x';await sleep(80);out.push('srcset broken = '+b(e));
e=mk();e.src=img(31,20);await sleep(80);e.removeAttribute('src');out.push('removed, at once = '+b(e));await sleep(80);out.push('removed = '+b(e));
e=mk();e.src=img(32,20);await sleep(80);e.src='';await sleep(80);out.push('then empty = '+b(e));
e=mk();e.src=img(33,20);await sleep(80);e.src=img(34,20);out.push('next, at once = '+e.getBoundingClientRect().width);await sleep(80);out.push('next = '+b(e));
// So large a change that the record of the changes does not keep it.
e=mk();e.src=img(35,20);await sleep(80);for(let i=0;i<3;i++)e.dataset.x=String(i).repeat(9<<20);e.removeAttribute('src');await sleep(80);out.push('removed with large changes = '+b(e));
e=mk();e.src=img(36,20);await sleep(80);let loads=0;e.onload=()=>loads++;for(let i=0;i<3;i++)e.dataset.x=String(i).repeat(9<<20);e.src=img(37,20);await sleep(150);out.push('next with large changes = '+b(e)+' loads '+loads);
return out.join('\n')})()
