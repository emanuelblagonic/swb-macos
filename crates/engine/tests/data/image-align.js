// The align attribute and the quirks of image buttons and of img.
(async () => { const out=[], r=document.getElementById('r');
const f=v=>+v.toFixed(2);
for (const [tag,sel] of [['<input type=image src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACgAAAAUCAIAAABwJOjsAAAAJ0lEQVR42mOUq7jDMBCAiWGAwKjFoxaPWjxq8ajFoxaPWjxqMf0BAG1cAZpPEvfzAAAAAElFTkSuQmCC"','input'],['<img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACgAAAAUCAIAAABwJOjsAAAAJ0lEQVR42mOUq7jDMBCAiWGAwKjFoxaPWjxq8ajFoxaPWjxqMf0BAG1cAZpPEvfzAAAAAElFTkSuQmCC"','img'],['<input type=image alt=Go src="x-none:1"','input']])
for (const a of ['left','right','top','middle','center','bottom','absmiddle','absbottom','absbottom','texttop','baseline','abscenter','MIDDLE','x']) {
 const d=document.createElement('div'); d.style.width='300px'; d.innerHTML='a '+tag+' align='+a+'> b'; r.append(d); await new Promise(k=>setTimeout(k,40));
 const im=d.querySelector(sel), q=im.getBoundingClientRect(), p=d.getBoundingClientRect(), s=getComputedStyle(im);
 out.push(sel+' '+(im.alt||'')+' '+a+' = '+[f(q.left-p.left),f(q.top-p.top),f(p.height)].join(' ')+' '+[s.verticalAlign,s.float,s.display].join(' ')); d.remove(); }
return out.join('\n'); })()
