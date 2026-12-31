// The texts of the properties of scroll-driven animations.
(async()=>{
const raf1=()=>new Promise(r=>requestAnimationFrame(r)),raf=async()=>{await raf1();await raf1()};
const out=[],root=document.getElementById('root');
const P='<div style="height:150px"></div>',Q='<div style="height:330px"></div>';
const T=(css,x='',c='')=>`<div class="t ${c}" id=t style="${css}">${x}</div>`;
const S=(x,css='')=>`<div class=sc id=s style="${css}">${x}</div>`;
const A='animation:w linear both;';
// A time: Chrome has a `CSSUnitValue` in percent, swb a number.
const v=x=>x===null||x===undefined?String(x):Math.round((typeof x=='number'?x:x.value)*1000)/1000;
const d=document.createElement('div');document.body.append(d);
const props=['animation-timeline','animation-range','animation-range-start','animation-range-end','scroll-timeline','scroll-timeline-name','scroll-timeline-axis','view-timeline','view-timeline-name','view-timeline-axis','view-timeline-inset','timeline-scope'];
const vals={'animation-timeline':['auto','none','--a','--a, scroll()','scroll(root block)','scroll(block)','scroll(inline self)','scroll(nearest)','view()','view(block)','view(x 10px)','view(10px 10px)','view(auto)','view(auto 1em)','view(10% y)','view(calc(1px + 10%) x)','foo','scroll(foo)'],
'animation-range':['normal','entry','entry exit','entry 0% exit 100%','entry 0% entry 100%','cover 10% 50px','10% 90%','entry 1em','contain 0% cover 50%','cover','entry-crossing 20%','scroll','normal 50%','50%','calc(10px + 5%) exit','entry 100% entry 0%'],
'animation-range-start':['entry 0%','entry','entry 50%','0%','10px','normal','scroll 5%'],
'animation-range-end':['entry 100%','entry','100%'],
'scroll-timeline':['--a','--a x','x --a','none','--a, --b y','--a block','none x','a'],
'scroll-timeline-name':['--a','none','--a, none','a'],'scroll-timeline-axis':['x','block, y','foo'],
'view-timeline':['--a','--a x 10px','--a 10px 20px x','--a auto','--a, --b inline 5%','none','--a 10px 10px'],
'view-timeline-name':['--a','none'],'view-timeline-axis':['x','inline'],'view-timeline-inset':['10px','10px 20%','auto','auto 10px','1em 1em','10px, 20px 5%','-10px'],
'timeline-scope':['none','all','--a','--a, --b','a','--a none']};
for(const p of props){out.push(p+' initial = '+getComputedStyle(d).getPropertyValue(p)); for(const x of vals[p]){d.style.cssText=''; d.style.setProperty(p,x); out.push('  '+p+': '+x+' = '+d.style.cssText+' | '+getComputedStyle(d).getPropertyValue(p))}}
d.style.cssText='animation:w 1s;scroll-timeline:--a;view-timeline:--b'; out.push('all = '+d.style.cssText);
d.style.cssText='animation-name:w;animation-timeline:scroll()'; out.push('animation text = '+getComputedStyle(d).animation+' | '+getComputedStyle(d).animationDuration);
d.style.cssText='animation-timeline:scroll();animation:w'; out.push('reset = '+getComputedStyle(d).animationTimeline);
for(const q of ['animation-timeline: scroll()','animation-timeline: view()','scroll-timeline: --a','timeline-scope: --a','animation-range: entry','view-timeline-inset: 1px']) out.push(q+' = '+CSS.supports(q));
const st=document.createElement('style'); st.textContent='@keyframes q{entry 0%{width:1px}exit 100%, 50%{width:2px}cover{width:3px}entry 10px{width:4px}ENTRY 5%{width:5px}entry 200%{width:6px}}'; document.head.append(st);
out.push('keyframes = '+st.sheet.cssRules[0].cssText.replace(/\s+/g,' '));
return out.join("\n")})()
