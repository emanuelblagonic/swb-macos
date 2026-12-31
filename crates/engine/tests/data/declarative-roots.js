// The shadow roots that the parser of a page makes from `template` elements with `shadowrootmode`,
// in the page `declarative-roots.html`, run by `declarative_roots.rs`. The answers of Chrome 159 are
// in `declarative-roots.txt`.
(async () => { const out = []; await new Promise(r => setTimeout(r, 100));
const d=(e)=>e?(e.shadowRoot?e.shadowRoot.mode+' '+e.shadowRoot.innerHTML:'none')+' | '+e.innerHTML:'missing';
for(const id of 'w1 ca cs cd cu m1 m2 m3 m4 s1 s2 s3 t1 t2 u1 u2 u3 u4 v1 l1 n1 q1 q2 q3 q4 q5 q6 o2 b1 b2 b3 b5 b6 b7 b8 b9 c1'.split(' '))out.push(id+' = '+d(document.getElementById(id)).replace(/\s+/g,' ').slice(0,150));
const r=id=>document.getElementById(id).shadowRoot;
out.push('slot = '+r('s1').slotAssignment+' registry '+(r('s2')&&r('s2').customElementRegistry===null)+' target '+(r('s3')&&r('s3').referenceTarget));
out.push('p parent = '+(document.querySelector('#u4 p').shadowRoot||{}).innerHTML);
out.push('color = '+getComputedStyle(document.getElementById('u3')).color+' '+getComputedStyle(r('l1').querySelector('p')).color);
out.push('deep = '+d(r('u3').getElementById('deep')));
customElements.define('c-u',class extends HTMLElement{constructor(){super(); const i=this.attachInternals(); log.push('c-u '+!!i.shadowRoot+' '+(i.shadowRoot&&i.shadowRoot.innerHTML)); const s=this.attachShadow({mode:'open'}); log.push('c-u again '+s.innerHTML+'.')}});
out.push('srcdoc = '+d(document.getElementById('f1').contentDocument.getElementById('a')));
const fd=document.getElementById('f2').contentDocument; fd.open(); fd.write('<div id=a><template shadowrootmode=open>frame write</template></div>'); fd.close(); out.push('frame write = '+d(fd.getElementById('a')));
const x=new XMLHttpRequest(); x.open('GET','data:text/html,<div id=a><template shadowrootmode=open>xhr</template></div>'); x.responseType='document'; await new Promise(q=>{x.onloadend=q;x.send()}); out.push('xhr = '+(x.response?d(x.response.getElementById('a')):'null'));
out.push('nested content = '+document.getElementById('b4').content.firstChild.shadowRoot.innerHTML);
{ const f=document.getElementById('b5').shadowRoot; out.push('flags = '+[f.delegatesFocus,f.clonable,f.serializable,f.mode]); out.push('clone = '+d(document.getElementById('b5').cloneNode(true))); out.push('getHTML = '+document.getElementById('b5').parentNode.querySelector('#b5').getHTML({serializableShadowRoots:true})); }
{ const f=document.getElementById('b8').shadowRoot; out.push('form = '+(f.querySelector('input').form===f.getElementById('ff'))); }
{ const h=document.getElementById('b2'); let e=''; try { h.attachShadow({mode:'open'}) } catch (x) { e=x.name } const r=h.attachShadow({mode:'closed'}); out.push('attach again = '+e+' '+r.childNodes.length+' '+r.mode); try { h.attachShadow({mode:'closed'}) } catch (x) { out.push('third = '+x.name) } }
out.push('set = '+(()=>{const h=document.createElement('div'); h.innerHTML='<div><template shadowrootmode=open>x</template></div>'; return !!h.firstChild.shadowRoot})());
const nd=document.implementation.createHTMLDocument(''); nd.open(); nd.write('<div id=a><template shadowrootmode=open>created write</template></div>'); nd.close(); out.push('created write = '+d(nd.getElementById('a')));
const rg=document.createRange(); out.push('fragment = '+rg.createContextualFragment('<div><template shadowrootmode=open>x</template></div>').firstChild.innerHTML);
out.push('later = '+later); log.forEach((l, i) => out.push('log ' + i + ' = ' + l)); return out.join('\n');})()
