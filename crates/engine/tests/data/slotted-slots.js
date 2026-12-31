// The computed styles of slots that are assigned to slots, and of what is assigned to them, in the page
// `slotted-slots.html`, run by `declarative_roots.rs`. The answers of Chrome 159 are in
// `slotted-slots.txt`.
(() => { const out = [];
for (const name of 'abcde') { const host = document.getElementById(name), root = host.shadowRoot;
const line = (what, e) => { if (!e) return; const c = getComputedStyle(e);
out.push(name + ' ' + what + ' = ' + [c.display, c.color, c.minHeight, c.marginTop, c.backgroundColor, c.borderTopWidth].join(' ')); };
line('slot', root.getElementById('mid')); line('fallback', root.getElementById('fb')); line('light slot', host.querySelector('slot')); line('p', host.querySelector('p')); }
return out.join('\n'); })()
