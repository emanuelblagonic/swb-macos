// Invalid geometry attributes.
(()=>{
const out=[]; const g=document.getElementById('g');
const IMG='data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"/>';
const at=(name,html)=>{ g.innerHTML=html; const e=g.firstElementChild, s=getComputedStyle(e), b=e.getBBox(); out.push(name+' = bbox '+[b.x,b.y,b.width,b.height].join(' ')+' | '+['x','y','width','height','cx','cy','r','rx','ry'].map(n=>n+' '+s.getPropertyValue(n)).join(' ')); };
for (const v of ['foo','auto','','-5','-5%','5q','5 5','5deg','5vw','var(--a)','calc(-5px)','max(1px,2px)','+5','.5e1','5PX',' 5 ','inherit','initial','none'])
 { at('rect '+v,`<rect x="${v}" y="${v}" width="${v}" height="${v}" rx="${v}" />`); at('circle '+v,`<circle cx="${v}" r="${v}"/>`); at('ellipse '+v,`<ellipse cx="${v}" rx="${v}" ry="7"/>`); }
at('ellipse one','<ellipse rx=5 />'); at('ellipse auto css','<ellipse rx=5 ry=7 style="ry:auto"/>');
at('rect rx auto css','<rect width=50 height=50 rx=5 style="rx:auto" ry=9 />');
at('em','<rect font-size=20 x=1em width=2em height=3em />');
at('var','<rect style="--a:7px" x="var(--a)" width="var(--a)" height="9"/>');
at('css var','<rect style="--a:7px;x:var(--a);width:var(--a)" height="9"/>');
at('css content-box','<rect width=50 height=30 style="padding:5px;box-sizing:border-box;min-width:80px;max-height:10px"/>');
at('css intrinsic','<rect width=50 height=30 style="width:max-content;height:fit-content"/>');
at('use','<use x=foo y=5% width=10 height=20 />');
return out.join('\n');
})()
