// Animations on scroll timelines that scripts pause, play and change, and the names of timelines.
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
{
// paused from the start with an offset
for(const css of ['animation:w linear both paused;animation-timeline:scroll()','animation:w 1s linear both paused;animation-timeline:view()']){
 root.innerHTML=S(P+T('')+Q); const s=document.getElementById('s'),t=document.getElementById('t'); s.scrollTop=100; await raf(); t.style.cssText=css; await raf();
 const a=t.getAnimations()[0]; let r=[getComputedStyle(t).width,a.playState,v(a.currentTime),v(a.startTime)]; s.scrollTop=200; await raf(); r.push(getComputedStyle(t).width); t.style.animationPlayState='running'; await raf(); r.push(getComputedStyle(t).width,a.playState,v(a.currentTime),v(a.startTime)); s.scrollTop=300; await raf(); r.push(getComputedStyle(t).width); t.style.animationPlayState='paused'; await raf(); s.scrollTop=100; await raf(); r.push(getComputedStyle(t).width,v(a.currentTime)); out.push('paused = '+r.join(' '));
}
// script control
root.innerHTML=S(P+T('animation:w linear both;animation-timeline:scroll()')+Q); let s=document.getElementById('s'),t=document.getElementById('t'); s.scrollTop=100; await raf(); let a=t.getAnimations()[0];
const say=n=>out.push(n+' = '+[getComputedStyle(t).width,a.playState,a.pending,v(a.currentTime),a.timeline===document.timeline?'clock':v(a.startTime)].join(' '));
a.pause(); say('pause() at once'); await raf(); say('pause()'); s.scrollTop=200; await raf(); say('pause() scrolled'); a.play(); say('play() at once'); await raf(); say('play()'); a.finish(); say('finish() at once'); await raf(); say('finish()'); s.scrollTop=100; await raf(); say('finish() scrolled');
a.cancel(); await raf(); say('cancel()'); a.play(); await raf(); say('play() after cancel'); a.reverse(); await raf(); say('reverse()'); s.scrollTop=300; await raf(); say('reverse() scrolled'); a.playbackRate=1; await raf(); say('rate 1'); a.playbackRate=2; await raf(); say('rate 2');s.scrollTop=100; await raf(); say('rate 2 scrolled');
a.timeline=document.timeline; await raf(); say('document timeline'); out.push(typeof a.effect.getTiming().duration+' '+a.effect.getTiming().duration);
// ready and finished promises
root.innerHTML=S(P+T('animation:w linear both;animation-timeline:scroll()')+Q); s=document.getElementById('s');t=document.getElementById('t'); a=t.getAnimations()[0]; a.ready.then(()=>out.push('  ready')); a.finished.then(()=>out.push('  finished')); await raf(); await raf(); out.push('at 0'); s.scrollTop=400; await raf(); out.push('at 400');
// two scrollers of one name in a scope, nested; change of name
root.innerHTML='<div id=c style="timeline-scope:--a">'+S(P+Q,'scroll-timeline:--b')+T('animation:w linear both;animation-timeline:--a')+'</div>'; s=document.getElementById('s');t=document.getElementById('t'); s.scrollTop=95; await raf(); const w=()=>getComputedStyle(t).width; out.push('no name '+w()); s.style.scrollTimelineName='--a'; await raf(); out.push('name comes '+w()); s.style.scrollTimelineName='none'; await raf(); out.push('name goes '+w());
s.style.scrollTimelineName='--a'; await raf(); s.style.overflow='visible'; await raf(); out.push('scroller goes '+w()); s.style.overflow='auto'; await raf(); out.push('scroller comes '+w()+' '+s.scrollTop); s.style.display='none'; await raf(); out.push('display none '+w()); s.style.display=''; await raf(); out.push('display again '+w());
}
{
let s,t; const get=()=>{s=document.getElementById("s");t=document.getElementById("t")}; const w=()=>getComputedStyle(t).width;
// script times
root.innerHTML=S(P+T('animation:w linear both;animation-timeline:scroll()')+Q); get(); s.scrollTop=100; await raf(); let a=t.getAnimations()[0];
const say=n=>out.push(n+' = '+[w(),a.playState,a.pending,v(a.currentTime),v(a.startTime)].join(' '));
for(const [n,f] of Object.entries({'currentTime=500':()=>{a.currentTime=500},'startTime=500':()=>{a.startTime=500},'currentTime=null':()=>{a.currentTime=null},'startTime=null':()=>{a.startTime=null},'timeline=null':()=>{a.timeline=null},'updateTiming':()=>{a.effect.updateTiming({duration:1000})}, 'updateTiming iterations':()=>{a.effect.updateTiming({iterations:2})}})){ try{f()}catch(e){out.push(n+' throws '+e.name)} await raf(); say(n) }
// names in a scope
root.innerHTML='<div id=c style="timeline-scope:--a">'+S(P+Q,'scroll-timeline:--b')+T('animation:w linear both;animation-timeline:--a')+'</div>'; get(); s.scrollTop=190; await raf(); a=t.getAnimations()[0]; say('no name'); s.style.scrollTimelineName='--a'; await raf(); say('name comes'); s.style.scrollTimelineName='none'; await raf(); say('name goes');
s.style.scrollTimelineName='--a'; await raf(); s.style.overflow='visible'; await raf(); say('scroller goes'); s.style.overflow='auto'; await raf(); out.push(s.scrollTop); say('scroller comes'); s.scrollTop=95; await raf(); say('scrolled'); s.style.display='none'; await raf(); say('display none'); s.style.display=''; await raf(); say('display again');
document.getElementById('c').style.timelineScope='none'; await raf(); say('scope goes');
// unknown names
for(const css of ['animation:w linear both;animation-timeline:--zz','animation:w 1s linear both;animation-timeline:--zz','animation:w 1s linear both;animation-timeline:none','animation:w 1s linear -0.5s both;animation-timeline:--zz','animation:w 1s linear -0.5s both paused;animation-timeline:none','animation:w linear both;animation-timeline:none']){ root.innerHTML=S(P+T(css)+Q); get(); await raf(); a=t.getAnimations()[0]; say(css)}
// the root
root.innerHTML=S(P+Q)+T('animation:w linear both;animation-timeline:--root'); get(); scrollTo(0,500); await raf(); a=t.getAnimations()[0]; say('root name'); t.style.animationTimeline='scroll(root)'; await raf(); say('scroll(root)'); scrollTo(0,0);
}
return out.join("\n")})()
