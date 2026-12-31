// When the time of a scroll timeline changes, the events, and changes of the timeline.
(async()=>{
const raf1=()=>new Promise(r=>requestAnimationFrame(r)),raf=async()=>{await raf1();await raf1()};
const out=[],root=document.getElementById('root');
const P='<div style="height:150px"></div>',Q='<div style="height:330px"></div>';
const T=(css,x='',c='')=>`<div class="t ${c}" id=t style="${css}">${x}</div>`;
const S=(x,css='')=>`<div class=sc id=s style="${css}">${x}</div>`;
const A='animation:w linear both;';
// A time: Chrome has a `CSSUnitValue` in percent, swb a number.
const v=x=>x===null||x===undefined?String(x):Math.round((typeof x=='number'?x:x.value)*1000)/1000;
let n=0; const say3=out.push.bind(out); out.push=x=>say3(String(++n)+" = "+x);
const W=e=>getComputedStyle(e).width;
// 1. when does a new animation have its time
root.innerHTML=S(P+T(A+'animation-timeline:scroll()')+Q); let s=document.getElementById('s'),t=document.getElementById('t'); s.scrollTop=200;
out.push('at once '+W(t)); let a=t.getAnimations()[0]; out.push('state '+[a.playState,a.pending,v(a.currentTime),v(a.startTime),'-']);
await raf1(); out.push('raf 1 '+W(t)+' '+[a.playState,a.pending,v(a.currentTime)]); await raf1(); out.push('raf 2 '+W(t)+' '+[a.playState,a.pending,v(a.currentTime)]); await raf1(); out.push('raf 3 '+W(t));
// 2. scroll then read
s.scrollTop=100; out.push('read after scroll '+W(t)+' '+'-'); s.dispatchEvent(new Event('x')); 
s.onscroll=()=>out.push('in scroll event '+W(t)); await raf1(); out.push('raf after scroll '+W(t)); await raf1(); out.push('raf after scroll 2 '+W(t)); s.onscroll=null;
// 3. content size changes
s.lastChild.style.height='830px'; out.push('read after size '+W(t)); await raf1(); out.push('raf after size '+W(t)); await raf1(); out.push('raf after size 2 '+W(t));
// 4. events
root.innerHTML=S(P+T('animation:w linear;animation-timeline:scroll();animation-range:20% 60%')+Q); s=document.getElementById('s');t=document.getElementById('t');
for(const n of ['animationstart','animationend','animationiteration','animationcancel']) t.addEventListener(n,e=>out.push('  event '+n+' '+e.elapsedTime));
a=t.getAnimations()[0]; a.onfinish=e=>out.push('  finish '+v(e.currentTime)+' '+'-'); await raf();
for(const y of [40,100,300,100,0,400]){s.scrollTop=y; await raf(); out.push('events at '+y+' '+W(t)+' '+a.playState+' '+v(a.currentTime));}
t.style.animation='none'; await raf(); 
// 5. iterations events
root.innerHTML=S(P+T('animation:w linear 4 alternate;animation-timeline:scroll()')+Q); s=document.getElementById('s');t=document.getElementById('t');
for(const n of ['animationstart','animationend','animationiteration']) t.addEventListener(n,e=>out.push('  event '+n+' '+e.elapsedTime)); await raf();
for(const y of [40,140,240,390,400]){s.scrollTop=y; await raf(); out.push('iter at '+y+' '+W(t));}
// 6. no overflow
root.innerHTML=S(T(A+'animation-timeline:scroll()')); await raf(); t=document.getElementById('t'); a=t.getAnimations()[0]; out.push('no overflow '+W(t)+' '+[a.playState,v(a.currentTime),v(a.startTime),'-']);
root.innerHTML=S(T('animation:w linear;animation-timeline:scroll()')); await raf(); t=document.getElementById('t'); out.push('no overflow fill none '+W(t));
root.innerHTML=S(T('animation:w linear both paused;animation-timeline:scroll()')); await raf(); t=document.getElementById('t'); a=t.getAnimations()[0]; out.push('no overflow paused '+W(t)+' '+[a.playState,v(a.currentTime)]);
document.getElementById('s').insertAdjacentHTML('beforeend',P); await raf(); out.push('overflow comes '+W(t)); 
// 7. change of timeline
root.innerHTML=S(P+T(A+'animation-timeline:scroll()')+Q); s=document.getElementById('s');t=document.getElementById('t'); s.scrollTop=100; await raf(); a=t.getAnimations()[0];
t.style.animationTimeline='view()'; await raf(); out.push('to view '+W(t)+' same '+(a===t.getAnimations()[0]));
t.style.animationTimeline='auto'; await raf(); out.push('to auto '+W(t)+' '+a.playState+' '+v(a.currentTime)+' '+(a.timeline===document.timeline?'clock':v(a.startTime))+' dur '+v(a.effect.getComputedTiming().duration));
t.style.animationTimeline='scroll()'; t.style.animationDuration='1s'; await raf(); out.push('back to scroll '+W(t)+' '+a.playState+' '+v(a.currentTime)+' '+v(a.startTime));
t.style.animationTimeline='none'; await raf(); out.push('to none '+W(t)+' '+a.playState+' '+v(a.currentTime)+' '+v(a.startTime)+'');
t.style.animationTimeline='scroll()'; await raf(); out.push('none to scroll '+W(t)+' '+a.playState+' '+v(a.currentTime));
t.style.animationRange='50% 100%'; await raf(); out.push('range '+W(t)+' '+a.playState+' '+v(a.currentTime)+' '+v(a.startTime));
s.scrollTop=300; await raf(); out.push('range at 300 '+W(t)); t.style.animationPlayState='paused'; await raf(); s.scrollTop=400; await raf(); out.push('paused at 300, scrolled '+W(t)+' '+v(a.currentTime)); t.style.animationPlayState='running'; await raf(); out.push('runs again '+W(t));
return out.join("\n")})()
