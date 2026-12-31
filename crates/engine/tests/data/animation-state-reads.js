// What each getter of an animation sees after a change of its element in the same task.

(async()=>{const out=[],r=document.getElementById('r');
const get={playState:a=>a.playState,currentTime:a=>a.currentTime===null?null:'t',startTime:a=>a.startTime===null?null:'t',pending:a=>a.pending,playbackRate:a=>a.playbackRate,replaceState:a=>a.replaceState,overallProgress:a=>a.overallProgress===null?null:'p',timing:a=>a.effect.getTiming().duration,computed:a=>{const t=a.effect.getComputedTiming();return t.duration+' '+(t.progress===null?null:'p')},keyframes:a=>a.effect.getKeyframes().length,target:a=>a.effect.target&&a.effect.target.id,effect:a=>!!a.effect,ready:a=>{a.ready;return '-'},finished:a=>{a.finished;return '-'},id:a=>a.id};
const change={none(){},paused(e){e.classList.add('p')},duration(e){e.classList.add('q')},hidden(e){e.style.display='none'},'no name'(e){e.style.animationName='none'},removed(e){e.remove()},'parent removed'(e){r.textContent=''},moved(e){r.append(e)}};
for(const c in change)for(const g in get){r.innerHTML='<div class=x id=d></div><p></p>';r.offsetWidth;const e=document.getElementById('d'),a=e.getAnimations()[0];await a.ready;change[c](e);const v=get[g](a);const s=a.playState;out.push(c+' '+g+' = '+v+' '+s)}
return out.join('\n')})()
