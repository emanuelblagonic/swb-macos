// What changes when a script changes the timing or the effect of a scroll-driven animation.
(async()=>{const out=[],root=document.getElementById('root');const wait=ms=>new Promise(f=>setTimeout(f,ms));const fr=async()=>{for(let i=0;i<3;i++)await new Promise(f=>requestAnimationFrame(f));await wait(5)};
// A time: Chrome has a `CSSUnitValue` in percent, swb a number.
const v=x=>x===null?'null':x&&typeof x==='object'?+x.value.toFixed(2):typeof x==='number'?+x.toFixed(2):x;
const run=async(n,anim,fn,tl='scroll()')=>{root.innerHTML=`<div class=sc><div class=t style="animation:${anim};animation-timeline:${tl}"></div><div style="height:300px"></div></div>`;const s=root.firstChild,t=s.firstChild;s.scrollTop=100;await fr();const a=t.getAnimations()[0];const show=()=>{const c=a.effect?a.effect.getComputedTiming():{};const g=a.effect?a.effect.getTiming():{};return [+parseFloat(getComputedStyle(t).width).toFixed(2),'d '+v(g.duration)+' '+v(g.delay)+' '+g.iterations+' '+g.fill,'c '+v(c.duration)+' '+v(c.endTime)+' '+v(c.progress)+' '+v(c.currentIteration),'t '+v(a.currentTime)+' '+v(a.startTime)+' '+a.playState].join(', ')};const r=[show()];try{await fn(a,t,s)}catch(e){r.push(String(e))}r.push('now '+show());await fr();r.push('later '+show());s.scrollTop=150;await fr();r.push('150 '+show());out.push(n+' = '+r.join(' ; '))};
await run('none','w 100s linear both',()=>{});
await run('same duration','w 100s linear both',a=>a.effect.updateTiming({duration:100000}));
await run('other duration','w 100s linear both',a=>a.effect.updateTiming({duration:50000}));
await run('duration on auto','w auto linear both',a=>a.effect.updateTiming({duration:5000}));
await run('duration auto','w 100s linear both',a=>a.effect.updateTiming({duration:'auto'}));
await run('delay','w 100s linear both',a=>a.effect.updateTiming({delay:100000}));
await run('delay on auto','w auto linear both',a=>a.effect.updateTiming({delay:1000}));
await run('iterations','w 100s linear both',a=>a.effect.updateTiming({iterations:2}));
await run('iterations on auto','w auto linear both',a=>a.effect.updateTiming({iterations:2}));
await run('end delay','w 100s linear both',a=>a.effect.updateTiming({endDelay:100000}));
await run('fill','w 100s linear both',a=>a.effect.updateTiming({fill:'none'}));
await run('new effect','w 100s linear both',(a,t)=>{a.effect=new KeyframeEffect(t,[{width:'0px'},{width:'100px'}],{duration:100000,fill:'both'})});
await run('new effect, other duration','w 100s linear both',(a,t)=>{a.effect=new KeyframeEffect(t,[{width:'0px'},{width:'100px'}],{duration:3000,fill:'both',delay:1000})});
await run('new effect, auto duration','w 100s linear both',(a,t)=>{a.effect=new KeyframeEffect(t,[{width:'0px'},{width:'100px'}],{fill:'both'})});
await run('no effect and back','w 100s linear both',async(a,t)=>{const e=a.effect;a.effect=null;await fr();a.effect=e});
await run('effect moved to a new animation','w 100s linear both',async(a,t)=>{const e=a.effect;const b=new Animation(e);b.play();await fr();out.push('b = '+(b.currentTime>0)+' '+v(e.getTiming().duration)+' '+v(e.getComputedTiming().duration)+' '+(a.effect===null));b.cancel()});
await run('keyframes','w 100s linear both',a=>a.effect.setKeyframes([{width:'0px'},{width:'50px'}]));
await run('css change after','w 100s linear both',async(a,t)=>{a.effect.updateTiming({duration:50000});t.style.animationDuration='20s';t.style.animationDelay='20s';await fr()});
await run('range change after a new effect','w 100s linear both',async(a,t)=>{a.effect=new KeyframeEffect(t,[{width:'0px'},{width:'100px'}],{duration:100000,fill:'both'});await fr();t.style.animationRange='25% 75%'});
await run('timeline auto after update','w 100s linear both paused',async(a,t)=>{a.effect.updateTiming({duration:50000});t.style.animationTimeline='auto'});
await run('fixed subject of view','w auto linear both',async(a,t)=>{t.style.position='fixed';t.style.top='30px'},'view()');
// Names in long lists: the last place of a name gives the axis, two elements of a name give an
// inactive timeline, and the nearest scope counts.
const L=(...n)=>Array.from({length:12},(_,i)=>'--x'+i).concat(n).join(),AX='--x0,--a,'+L('--a');
const names=async(n,html)=>{root.innerHTML=html;for(const s of root.querySelectorAll('.sc'))s.scrollTop=100;await fr();out.push(n+' = '+[...root.querySelectorAll('.t')].map(t=>+parseFloat(getComputedStyle(t).width).toFixed(2)+' '+(t.getAnimations()[0]?v(t.getAnimations()[0].currentTime):'-')).join(', '))};
const U=n=>`<div class=t style="animation:w linear both;animation-timeline:${n}"></div>`,D=(css,x='')=>`<div class=sc style="${css}">${x}<div style="height:300px"></div></div>`,O=(n,x)=>`<div style="timeline-scope:${n}">${x}</div>`;
await names('one of many names',O(L('--a','--b'),U('--a')+U('--b')+U('--c')+D('scroll-timeline-name:'+L('--a'))));
await names('two of many names',O(L('--a','--b'),U('--a')+U('--b')+D('scroll-timeline-name:'+L('--a'))+D('scroll-timeline-name:'+L('--b','--a'))));
await names('the last place of a name',O('--a',U('--a')+D(`scroll-timeline-name:${AX};scroll-timeline-axis:x,x,y,y,y,y,y,y,y,y,y,y,y,y,y`)));
await names('scopes in scopes',O(L('--a'),U('--a')+O('--a',U('--a')+D('scroll-timeline-name:--a'))+O(L('--b'),U('--b')+U('--a')+D('scroll-timeline-name:'+L('--b')))));
await names('scopes in scopes, two inside',O('--a',U('--a')+O('--a',U('--a')+D('scroll-timeline-name:--a')+D('scroll-timeline-name:--a'))+D('scroll-timeline-name:--a')));
await names('own names before a scope',O('--a','<div class=sc style="scroll-timeline-name:--a;timeline-scope:--a">'+U('--a')+'<div style="height:300px"></div></div>'));
// A subject of `view()` that stays in the window, or is in a box that does.
for(const [n,h] of Object.entries({'fixed subject':'<div class=t style="position:fixed;top:30px;animation:w linear both;animation-timeline:view()"></div>','in a fixed box':'<div style="position:fixed;top:30px"><div class=t style="animation:w linear both;animation-timeline:view()"></div></div>','fixed in a transform':'<div style="transform:scale(1);height:50px"><div class=t style="position:fixed;top:30px;animation:w linear both;animation-timeline:view()"></div></div>','fixed in a scroller':'<div class=sc><div class=t style="position:fixed;top:30px;animation:w linear both;animation-timeline:view()"></div><div style="height:300px"></div></div>'})){
 root.innerHTML='<div style="height:100px"></div>'+h+'<div style="height:2000px"></div>';const r=[];const t=root.querySelector('.t');
 for(const y of [0,60,300,900]){scrollTo(0,y);await fr();r.push(+parseFloat(getComputedStyle(t).width).toFixed(1))}
 out.push(n+' = '+r.join(' '))}
scrollTo(0,0);
return out.join('\n')})()
