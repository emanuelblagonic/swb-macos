// When the focused element loses the focus.

(async()=>{const out=[],$=i=>document.getElementById(i),t=$('t'),b=$('b'),d=$('d'),e=$('e'),p=$('p'),f=$('f'),o=$('o');
const act=()=>document.activeElement.id||document.activeElement.localName;const frame=()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r)));
const acts={none(){},width(){document.body.offsetWidth},color(){getComputedStyle(d).color},focus(){e.focus()},'focus b hidden'(){f.focus()},hit(){document.elementFromPoint(5,5)},blur(){e.blur()}};
for(const n in acts){for(const from of [null,o]){if(from)from.focus();else document.activeElement.blur();d.showModal();const a=act();d.close();const c=act();acts[n]();const g=act();await frame();out.push(`${n} ${from?'from o':''} = ${a} ${c} ${g} ${act()}`)}}
o.blur();for(const n in acts){d.show();const a=act();d.close();const c=act();acts[n]();const g=act();await frame();out.push(`show ${n} = ${a} ${c} ${g} ${act()}`);document.activeElement.blur()}
for(const n in acts){p.showPopover();const a=act();p.hidePopover();const c=act();acts[n]();const g=act();await frame();out.push(`popover ${n} = ${a} ${c} ${g} ${act()}`);document.activeElement.blur()}
for(const n in acts){b.focus();const a=act();t.className='h';const c=act();acts[n]();const g=act();await frame();out.push(`hidden ${n} = ${a} ${c} ${g} ${act()}`);t.className='';document.activeElement.blur()}
for(const n in acts){b.focus();const a=act();t.inert=true;const c=act();acts[n]();const g=act();await frame();out.push(`inert ${n} = ${a} ${c} ${g} ${act()}`);t.inert=false;document.activeElement.blur()}
b.focus();b.disabled=true;out.push('disabled = '+act());b.focus();out.push('disabled focus = '+act());await frame();out.push('disabled later = '+act());
return out.join('\n')})()
