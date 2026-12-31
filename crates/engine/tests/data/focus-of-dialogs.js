// The focus and its events at the close of dialogs.

(async()=>{const out=[],$=i=>document.getElementById(i),d=$('d'),e=$('e'),o=$('o');
const act=()=>document.activeElement.id||document.activeElement.localName;
const run=(n,from,open,f)=>{if(from)from.focus();else document.activeElement.blur();const ev=[];for(const t of ['focus','blur'])document.addEventListener(t,x=>ev.push(t+' '+(x.target.id||x.target.nodeName)),{capture:true,signal:c.signal});d[open]();const a=act();f();const b=act();d.close();out.push(n+' = '+[a,b,act()].join(' ')+' ['+ev.join()+']')};let c;
for(const open of ['show','showModal'])for(const [fn,from] of [['body',null],['o',o]])for(const [n,f] of [['in',()=>{}],['blurred',()=>e.blur()],['out',()=>o.focus()],['out r',()=>$('r').focus()]]){c=new AbortController;run([open,fn,n].join(' '),from,open,f);c.abort()}
const g=document.createElement('button');document.body.append(g);g.focus();d.showModal();g.remove();d.close();out.push('previous removed = '+act());
$('r').focus();d.showModal();$('r').disabled=true;d.close();out.push('previous disabled = '+act());$('r').disabled=false;
$('r').focus();d.showModal();$('r').hidden=true;d.close();out.push('previous hidden = '+act());$('r').hidden=false;
$('r').focus();d.show();$('r').hidden=true;d.close();out.push('previous hidden, show = '+act());
document.activeElement.blur();d.showModal();d.remove();out.push('removed = '+act());document.body.append(d);d.open=false;
document.activeElement.blur();d.showModal();d.open=false;out.push('open removed = '+act());d.open=true;d.close();out.push('then closed = '+act());
document.activeElement.blur();d.open=true;e.focus();d.close();out.push('open attribute = '+act());
document.activeElement.blur();d.show();d.close();d.open=true;e.focus();d.close();out.push('open attribute after a show = '+act());
const d2=document.createElement('dialog');d2.innerHTML='<button id=z>z</button>';document.body.append(d2);d2.open=true;document.getElementById('z').focus();d2.close();out.push('open attribute first = '+act());
return out.join('\n')})()
