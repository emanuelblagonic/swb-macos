// Keyframes with the names of ranges.
(async()=>{
const raf1=()=>new Promise(r=>requestAnimationFrame(r)),raf=async()=>{await raf1();await raf1()};
const out=[],root=document.getElementById('root');
const P='<div style="height:150px"></div>',Q='<div style="height:330px"></div>';
const T=(css,x='',c='')=>`<div class="t ${c}" id=t style="${css}">${x}</div>`;
const S=(x,css='')=>`<div class=sc id=s style="${css}">${x}</div>`;
const A='animation:w linear both;';
// A time: Chrome has a `CSSUnitValue` in percent, swb a number.
const v=x=>x===null||x===undefined?String(x):Math.round((typeof x=='number'?x:x.value)*1000)/1000;
const cases={};
for(const k of ['o','p','q','r','s','u']) for(const r of ['normal','contain','entry','cover 50% cover 100%']) cases[k+' '+r]=[S(P+T(`animation:${k} linear both;animation-timeline:view();animation-range:${r}`)+Q),[0,50,55,60,70,90,110,130,150,160,170,200]];
for(const k of ['a','b','c','d','e','f','g']) for(const r of ['normal','contain','entry','cover 0% entry 100%']) cases[k+' '+r]=[S(P+T(`animation:${k} linear both;animation-timeline:view();animation-range:${r}`)+Q),[0,50,60,70,110,150,160,170,200]];
for(const [n,css] of Object.entries({clock:'animation:p 1s linear both paused -0.5s',scroll:'animation:p linear both;animation-timeline:scroll()','only on the clock':'animation:o 1s linear both paused -0.5s'})) cases[n]=[S(P+T(css)+Q),[0,100,200,400]];
// All cases stand on the page at once: cases[name] = [html, scroll offsets].
const all=Object.entries(cases).map(([n,[h,ys]])=>{const box=document.createElement('div'); box.innerHTML=h; root.append(box);
 return {n,ys,s:box.querySelector('#s'),t:box.querySelector('#t'),row:[],across:/^(rtl|inline axis)/.test(n),pseudo:n=='pseudo'?'::before':undefined}});
await raf();
for(let i=0;i<Math.max(...all.map(c=>c.ys.length));i++){
 for(const c of all) if(i<c.ys.length){ if(c.across) c.s.scrollLeft=c.n[0]=='r'?-c.ys[i]:c.ys[i]; else c.s.scrollTop=c.ys[i]; }
 await raf();
 for(const c of all) if(i<c.ys.length){ const s=getComputedStyle(c.t,c.pseudo); c.row.push(parseFloat(s.width)+(c.n=='two animations'?'/'+s.getPropertyValue('--p'):'')); }
}
for(const c of all){ const a=c.t.getAnimations()[0];
 // The offset of a keyframe with a range name is an object in Chrome, and null in swb.
 out.push(c.n+' = '+c.row.join(' ')+' | '+(a?a.effect.getKeyframes().map(f=>(typeof f.offset=='number'?v(f.offset):'range')+':'+v(f.computedOffset)).join(' '):'none')); }
return out.join("\n")})()
