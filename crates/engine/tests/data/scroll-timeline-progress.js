// The progress of animations on scroll and view timelines.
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
const one={
 'scroll() nearest':['animation:w linear;animation-timeline:scroll()'],
 'scroll() with duration':['animation:w 1s linear;animation-timeline:scroll()'],
 'scroll() both':['animation:w linear both;animation-timeline:scroll()'],
 'scroll() ease':['animation:w ease;animation-timeline:scroll()'],
 'scroll(self)':['animation:w linear;animation-timeline:scroll(self)'],
 'scroll(root)':['animation:w linear;animation-timeline:scroll(root)'],
 'scroll(x)':['animation:w linear;animation-timeline:scroll(x)'],
 'view()':['animation:w linear;animation-timeline:view()'],
 'view() both':['animation:w linear both;animation-timeline:view()'],
 'view() entry':['animation:w linear both;animation-timeline:view();animation-range:entry'],
 'view() exit':['animation:w linear both;animation-timeline:view();animation-range:exit'],
 'view() contain':['animation:w linear both;animation-timeline:view();animation-range:contain'],
 'view() 20% 80%':['animation:w linear both;animation-timeline:view();animation-range:cover 20% cover 80%'],
 'view(20px)':['animation:w linear both;animation-timeline:view(20px)'],
 'range px':['animation:w linear both;animation-timeline:scroll();animation-range:0 100px'],
 'range calc':['animation:w linear both;animation-timeline:scroll();animation-range:10% calc(100% - 50px)'],
 'iterations 2':['animation:w linear 2;animation-timeline:scroll()'],
 'reverse':['animation:w linear reverse;animation-timeline:scroll()'],
 'infinite':['animation:w linear infinite;animation-timeline:scroll()'],
 'delay 1s dur 1s':['animation:w 1s linear 1s both;animation-timeline:scroll()'],
 'delay 1s auto':['animation:w linear 1s both;animation-timeline:scroll()'],
 'none':['animation:w linear both;animation-timeline:none'],
 'auto 0s':['animation:w linear both'],
 'named missing':['animation:w linear both;animation-timeline:--nope'],
 'paused':['animation:w linear paused;animation-timeline:scroll()'],
};
for(const [n,[css]] of Object.entries(one)) cases[n]=[S(P+T(css)+Q),[0,50,100,200,400]];
const two={
 'named scroll timeline on scroller': S(P+T(A+'animation-timeline:--a')+Q,'scroll-timeline:--a'),
 'named scroll timeline y': S(P+T(A+'animation-timeline:--a')+Q,'scroll-timeline:--a y'),
 'named scroll timeline x': S(P+T(A+'animation-timeline:--a')+Q,'scroll-timeline:--a x'),
 'named scroll timeline outside': S(P+Q,'scroll-timeline:--a')+T(A+'animation-timeline:--a'),
 'timeline-scope outside': '<div style="timeline-scope:--a">'+S(P+Q,'scroll-timeline:--a')+T(A+'animation-timeline:--a')+'</div>',
 'timeline-scope all': '<div style="timeline-scope:all">'+S(P+Q,'scroll-timeline:--a')+T(A+'animation-timeline:--a')+'</div>',
 'later sibling of scroller': '<div>'+S(P+Q,'scroll-timeline:--a')+T(A+'animation-timeline:--a')+'</div>',
 'named view timeline self': S(P+T(A+'view-timeline:--v;animation-timeline:--v')+Q),
 'named view timeline parent': S(P+'<div style="view-timeline:--v">'+T(A+'animation-timeline:--v')+'</div>'+Q),
 'named view timeline inset': S(P+T(A+'view-timeline:--v y 10px 30px;animation-timeline:--v')+Q),
 'view-timeline-inset': S(P+T(A+'view-timeline:--v;view-timeline-inset:10% auto;animation-timeline:--v')+Q),
 'keyframes with entry': S(P+T('animation:o linear both;animation-timeline:view()')+Q),
 'keyframes with entry, scroll()': S(P+T('animation:o linear both;animation-timeline:scroll()')+Q),
 'two animations': S(P+T('animation:w linear both,v linear both;animation-timeline:--x,scroll()')+Q),
 'range entry-crossing': S(P+T(A+'animation-timeline:view();animation-range:entry-crossing')+Q),
 'range exit-crossing': S(P+T(A+'animation-timeline:view();animation-range:exit-crossing')+Q),
 'range scroll': S(P+T(A+'animation-timeline:view();animation-range:scroll')+Q),
 'range-start only': S(P+T(A+'animation-timeline:view();animation-range-start:contain')+Q),
 'range entry 50% exit 50%': S(P+T(A+'animation-timeline:view();animation-range:entry 50% exit 50%')+Q),
 'tall subject contain': S(P+'<div style="height:220px"></div>'.replace('<div','<div id=t2')+T(A+'animation-timeline:view();animation-range:contain;height:220px')+Q),
 'tall subject cover': S(P+T(A+'animation-timeline:view();height:220px')+Q),
 'tall subject entry': S(P+T(A+'animation-timeline:view();animation-range:entry;height:220px')+Q),
 'tall subject exit': S(P+T(A+'animation-timeline:view();animation-range:exit;height:220px')+Q),
 'tall subject entry-crossing': S(P+T(A+'animation-timeline:view();animation-range:entry-crossing;height:220px')+Q),
 'overflow hidden scroller': S(P+T(A+'animation-timeline:scroll()')+Q,'overflow:hidden'),
 'overflow clip': S(P+T(A+'animation-timeline:scroll(nearest)')+Q,'overflow:clip'),
 'subject transform': S(P+T(A+'animation-timeline:view();transform:translateY(40px)')+Q),
 'parent transform': S(P+'<div style="transform:translateY(40px)">'+T(A+'animation-timeline:view()')+'</div>'+Q),
 'subject relative': S(P+T(A+'animation-timeline:view();position:relative;top:40px')+Q),
 'subject sticky': S(P+T(A+'animation-timeline:view();position:sticky;top:0')+Q),
 'scroll padding': S(P+T(A+'animation-timeline:view()')+Q,'scroll-padding:30px 0 10px'),
 'subject absolute outside': '<div class=sc style="position:static;" id=s>'+P+T(A+'animation-timeline:scroll();position:absolute;top:0;left:300px')+Q+'</div>',
 'subject fixed': S(P+T(A+'animation-timeline:scroll();position:fixed;top:0;left:300px')+Q),
 'rtl x': '<div dir=rtl>'+S('<div style="width:600px;height:20px">'+T(A+'animation-timeline:scroll(x)')+'</div>')+'</div>',
 'inline axis': S('<div style="width:600px;height:20px">'+T(A+'animation-timeline:scroll(inline)')+'</div>'),
 'border padding': S(P+T(A+'animation-timeline:view()')+Q,'border:10px solid;padding:15px'),
 'display none': S(P+T(A+'animation-timeline:view();display:none')+Q),
 'inside display contents': S(P+'<div style="display:contents">'+T(A+'animation-timeline:view()')+'</div>'+Q),
 'pseudo': S(P+T('','','pseudo')+Q),
};
for(const [n,h] of Object.entries(two)) cases[n]=[h,[0,60,100,160,200,300]];
const add=(n,h,ys=[0,60,100,160,200,300])=>{cases[n]=[h,ys]};
add('view no overflow',S(T(A+'animation-timeline:view()')));
add('view overflow hidden',S(P+T(A+'animation-timeline:view()')+Q,'overflow:hidden'));
add('zero duration',S(P+T('animation:w 0s linear both;animation-timeline:scroll()')+Q));
add('infinite 1s both',S(P+T('animation:w 1s linear infinite both;animation-timeline:scroll()')+Q));
add('delay 1s auto',S(P+T('animation:w linear both;animation-delay:1s;animation-timeline:scroll()')+Q));
add('delay -1s 2s',S(P+T('animation:w 2s linear -1s both;animation-timeline:scroll()')+Q));
add('iterations 0',S(P+T('animation:w linear 0 both;animation-timeline:scroll()')+Q));
add('iterations 1.5',S(P+T('animation:w linear 1.5 both;animation-timeline:scroll()')+Q));
add('range reversed',S(P+T(A+'animation-timeline:scroll();animation-range:60% 20%')+Q));
add('range reversed no fill',S(P+T('animation:w linear;animation-timeline:scroll();animation-range:60% 20%')+Q));
add('no fill range 20 60',S(P+T('animation:w linear;animation-timeline:scroll();animation-range:20% 60%')+Q),[0,79,80,81,160,239,240,241]);
add('no fill whole',S(P+T('animation:w linear;animation-timeline:scroll()')+Q),[0,1,399,400]);
add('no fill reverse whole',S(P+T('animation:w linear reverse;animation-timeline:scroll()')+Q),[0,1,399,400]);
add('steps',S(P+T('animation:w steps(4) both;animation-timeline:scroll()')+Q),[0,99,100,101,200,400]);
add('sticky top 0 exit',S(P+T(A+'animation-timeline:view();animation-range:exit;position:sticky;top:0')+Q));
add('sticky top 0 contain',S(P+T(A+'animation-timeline:view();animation-range:contain;position:sticky;top:0')+Q));
add('sticky top 0 entry',S(P+T(A+'animation-timeline:view();animation-range:entry;position:sticky;top:0')+Q));
add('sticky top 40',S(P+T(A+'animation-timeline:view();position:sticky;top:40px')+Q));
add('sticky bottom 0',S(P+T(A+'animation-timeline:view();position:sticky;bottom:0')+Q));
add('sticky bottom 0 entry',S(P+T(A+'animation-timeline:view();animation-range:entry;position:sticky;bottom:0')+Q));
add('sticky parent',S(P+'<div style="position:sticky;top:0">'+T(A+'animation-timeline:view()')+'</div>'+Q));
add('sticky in short parent',S(P+'<div style="height:60px">'+T(A+'animation-timeline:view();position:sticky;top:0')+'</div>'+Q));
add('inline subject',S(P+'<div>abc <span id=t style="'+A+'animation-timeline:view()">word</span></div>'+Q));
add('nested scrollers',S(P+'<div style="overflow:auto;height:50px">'+T(A+'animation-timeline:scroll()')+'<div style="height:200px"></div></div>'+Q));
add('two names, nearest wins','<div style="scroll-timeline:--a;overflow:auto;height:150px"><div style="height:400px">'+S(P+T(A+'animation-timeline:--a')+Q,'scroll-timeline:--a')+'</div></div>');
add('view and scroll of one name on one',S(P+T(A+'view-timeline:--a;animation-timeline:--a')+Q,'scroll-timeline:--a'));
add('scroll and view timeline same element',S(P+T(A+'animation-timeline:--a')+Q,'scroll-timeline:--a;view-timeline:--a'));
add('scope with two','<div style="timeline-scope:--a"><div style="scroll-timeline:--a;overflow:auto;height:50px"><div style="height:400px"></div></div>'+S(P+Q,'scroll-timeline:--a')+T(A+'animation-timeline:--a')+'</div>');
add('scope inner scroller','<div style="timeline-scope:--a">'+S(P+T(A+'animation-timeline:--a')+Q,'scroll-timeline:--a')+'</div>');
add('scope without',S('<div style="timeline-scope:--a">'+P+T(A+'animation-timeline:--a')+Q+'</div>','scroll-timeline:--a'));
add('scroll-timeline on non scroller',S('<div style="scroll-timeline:--a">'+P+T(A+'animation-timeline:--a')+Q+'</div>'));
add('inset percent port',S(P+T(A+'animation-timeline:view(25%)')+Q));
add('zoom scrollbar gutter',S(P+T(A+'animation-timeline:view()')+Q,'border-top:7px solid;padding-top:11px;scroll-padding-top:20px'));
for(const r of ['0% 60%','20% 60%','20% 100%','0% 100%','-20% 100%','0% 120%']) for(const f of ['none','both']) add('range '+r+' '+f,S(P+T(`animation:w linear ${f};animation-timeline:scroll();animation-range:${r}`)+Q),[0,40,80,160,240,320,400]);
// All cases stand on the page at once: cases[name] = [html, scroll offsets].
const all=Object.entries(cases).map(([n,[h,ys]])=>{const box=document.createElement('div'); box.innerHTML=h; root.append(box);
 return {n,ys,s:box.querySelector('#s'),t:box.querySelector('#t'),row:[],across:/^(rtl|inline axis)/.test(n),pseudo:n=='pseudo'?'::before':undefined}});
await raf();
for(let i=0;i<Math.max(...all.map(c=>c.ys.length));i++){
 for(const c of all) if(i<c.ys.length){ if(c.across) c.s.scrollLeft=c.n[0]=='r'?-c.ys[i]:c.ys[i]; else c.s.scrollTop=c.ys[i]; }
 await raf();
 for(const c of all) if(i<c.ys.length){ const s=getComputedStyle(c.t,c.pseudo); c.row.push(parseFloat(s.width)+(c.n=='two animations'?'/'+s.getPropertyValue('--p'):'')); }
}
for(const c of all){ const a=c.t.getAnimations({subtree:true})[0]; let s='none';
 if(a){ const e=a.effect.getComputedTiming(),g=a.effect.getTiming();
  s=[a.playState,'now '+v(a.currentTime),'start '+(a.timeline===document.timeline?'clock':v(a.startTime)),'duration '+g.duration+' '+v(e.duration),'delay '+v(e.delay),'end '+v(e.endTime),'active '+v(e.activeDuration),'progress '+v(e.progress)].join(', '); }
 out.push(c.n+' = '+c.row.join(' ')+' | '+s); }
root.innerHTML=T(A+'animation-timeline:scroll()')+'<div style="height:3000px"></div>'; const t=document.getElementById('t'); await raf();
for(const y of [0,300,600]){ scrollTo(0,y); await raf(); out.push('window '+y+' = '+getComputedStyle(t).width+' of '+(document.documentElement.scrollHeight-innerHeight)); }
return out.join("\n")})()
