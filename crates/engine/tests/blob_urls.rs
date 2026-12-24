//! `blob:` URLs of images, scripts, modules, style sheets and `import()`
//! (`document/blobs.rs`). The expected values are Chrome 159's, measured with the same
//! steps on a local server; a departure is named where it is.

// Test helpers outside `#[test]` functions unwrap too.
#![allow(clippy::unwrap_used)]

use std::time::Duration;

mod common;
use common::{on_page_thread, open_site, settle, until, value};

/// `url(text, type)` makes a Blob URL; `ev(element, start)` starts a load and gives the name
/// of its event.
const HEAD: &str = r"<!DOCTYPE html><body><p id=t>t</p><script>
const T=[];const log=(k,v)=>T.push(k+': '+v);
const png=Uint8Array.from(atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=='),c=>c.charCodeAt(0));
const url=(t,k)=>URL.createObjectURL(new Blob([t],k===undefined?{}:{type:k}));
const ev=(e,start)=>new Promise(r=>{e.onload=()=>r('load');e.onerror=()=>r('error');start(e)});
const img=async(name,type,o={})=>{const u=url(png,type),i=new Image();
 if(o.before)URL.revokeObjectURL(u);
 const p=ev(i,e=>{if(o.co)e.crossOrigin=o.co;e.src=u+(o.frag||'')});if(o.revoke)URL.revokeObjectURL(u);
 log(name,await p);
 if(o.canvas){const c=document.createElement('canvas').getContext('2d');c.drawImage(i,0,0);
  try{c.getImageData(0,0,1,1);log(name+' canvas','clean')}catch(e){log(name+' canvas',e.name)}}};
const script=async(name,type,o={})=>{const u=url('window.ran++',type),s=document.createElement('script');
 if(o.kind)s.type=o.kind;window.ran=0;
 const p=ev(s,e=>{e.src=u;document.body.append(e)});if(o.revoke)URL.revokeObjectURL(u);
 log(name,await p+' '+ran)};
const imp=async(name,type,o={})=>{const u=url(o.text||'export default 7;export const here=import.meta.url',type);
 const p=import(u);if(o.revoke)URL.revokeObjectURL(u);
 try{const m=await p;log(name,m.default+' '+(m.here===u))}catch(e){log(name,e.name)}};
const css=async(name,type,o={})=>{const u=url('#t{color:rgb(1,2,3)}',type),l=document.createElement('link');l.rel='stylesheet';
 const p=ev(l,e=>{e.href=u;document.head.append(e)});if(o.revoke)URL.revokeObjectURL(u);await p;
 let n;try{n=l.sheet.cssRules.length}catch(e){n=e.name}
 log(name,getComputedStyle(t).color+' '+n);l.remove()};
</script>";

/// The log of the steps `script`, an async function body.
fn log_of(script: &str) -> Vec<String> {
    let html = format!(
        "{HEAD}<script>(async()=>{{{script}}})().catch(e=>log('failed',e)).then(()=>T.push('END'))</script>"
    );
    on_page_thread(move || {
        let (mut page, _site) = open_site(&html, |_| None);
        settle(&mut page);
        until(
            &mut page,
            "T.includes('END')",
            Duration::from_secs(20),
            |page| {
                page.run_event_loop(Duration::from_millis(100), Duration::from_secs(5));
            },
        );
        let log = value(&mut page, "T.slice(0,-1).join('|')");
        log.trim_matches('"')
            .split('|')
            .map(str::to_owned)
            .collect()
    })
}

#[test]
fn images_load_from_blobs() {
    assert_eq!(
        log_of(
            "await img('png','image/png',{canvas:1});await img('no type');\
             await img('text','text/plain');await img('fragment','image/png',{frag:'#x'});\
             await img('cors','image/png',{co:'anonymous',canvas:1});\
             await img('revoked before','image/png',{before:1});\
             await img('revoked in the task','image/png',{revoke:1})"
        ),
        [
            "png: load",
            "png canvas: clean",
            "no type: load",
            "text: load",
            "fragment: load",
            "cors: load",
            "cors canvas: clean",
            "revoked before: error",
            "revoked in the task: error",
        ]
    );
}

/// A classic script runs whatever the type of its blob; a module needs a JavaScript type.
#[test]
fn scripts_and_modules_load_from_blobs() {
    assert_eq!(
        log_of(
            "await script('js','text/javascript');await script('no type');\
             await script('png','image/png');await script('csv','text/csv');\
             await script('revoked','text/javascript',{revoke:1});\
             await script('module','text/javascript',{kind:'module'});\
             await script('module, no type',undefined,{kind:'module'});\
             await script('module, revoked','text/javascript',{kind:'module',revoke:1})"
        ),
        [
            "js: load 1",
            "no type: load 1",
            "png: load 1",
            "csv: load 1",
            "revoked: load 1",
            "module: load 1",
            "module, no type: error 0",
            "module, revoked: load 1",
        ]
    );
}

/// `import()` of a blob, as code playgrounds do it: with other blobs as dependencies.
#[test]
fn import_loads_modules_from_blobs() {
    assert_eq!(
        log_of(
            "await imp('js','text/javascript');\
             await imp('charset','application/javascript;charset=utf-8');\
             await imp('no type');await imp('text','text/plain');\
             await imp('revoked','text/javascript',{revoke:1});\
             const a=url('export default 5','text/javascript');\
             await imp('nested','text/javascript',{text:`export {default} from '${a}';export const here=import.meta.url`});\
             await imp('relative','text/javascript',{text:`export {default} from './x.js'`})"
        ),
        [
            "js: 7 true",
            "charset: 7 true",
            "no type: TypeError",
            "text: TypeError",
            "revoked: 7 true",
            "nested: 5 true",
            "relative: TypeError",
        ]
    );
}

/// Departure: a sheet whose URL the same task revokes does not load (Chrome takes its
/// content when the `link` is inserted).
#[test]
fn style_sheets_load_from_blobs() {
    assert_eq!(
        log_of(
            "await css('css','text/css');await css('no type');\
             await css('revoked','text/css',{revoke:1})"
        ),
        [
            "css: rgb(1, 2, 3) 1",
            "no type: rgb(1, 2, 3) 1",
            "revoked: rgb(0, 0, 0) 0",
        ]
    );
}

/// A frame of the same origin has the URLs of its parent. A sandboxed document finds its
/// own, whose origin is `null`, and not those of the page.
#[test]
fn a_document_finds_the_blobs_of_its_origin_only() {
    let log = log_of(
        "const f=document.createElement('iframe');document.body.append(f);\
         const d=f.contentDocument,i=d.createElement('img');\
         log('same origin',await ev(i,e=>{e.src=url(png,'image/png');d.body.append(e)}));\
         const s=document.createElement('iframe');s.sandbox='allow-scripts';\
         const theirs=url('0','text/javascript');\
         s.srcdoc=`<body><script>const run=(n,u)=>{const s=document.createElement('script');s.src=u;\
           s.onload=()=>parent.postMessage(n+' load','*');s.onerror=()=>parent.postMessage(n+' error','*');\
           document.body.append(s)};\
           run('own',URL.createObjectURL(new Blob(['1'])));run('other','${theirs}')<\\/script>`;\
         const got=[];const both=new Promise(r=>onmessage=e=>{got.push(e.data);got.length>1&&r()});\
         document.body.append(s);await both;log('sandboxed',got.sort())",
    );
    assert_eq!(
        log,
        ["same origin: load", "sandboxed: other error,own load"]
    );
}

/// Many requests of one large blob do not hold its bytes many times: those without room fail,
/// and the page goes on.
#[test]
fn the_blobs_on_their_way_have_a_budget() {
    let log = log_of(
        "const u=URL.createObjectURL(new Blob([new Uint8Array(40<<20)],{type:'image/png'}));\
         let n=0;await Promise.all([...Array(40).keys()].map(k=>ev(new Image(),e=>e.src=u+'#'+k).then(()=>n++)));\
         log('ended',n);await img('after','image/png')",
    );
    assert_eq!(log, ["ended: 40", "after: load"]);
}

/// Nor do they fail in a frame while the page has room: 12 images of 8 MiB start in one task.
#[test]
fn many_blobs_load_at_once_in_a_frame() {
    let log = log_of(
        "const f=document.createElement('iframe');document.body.append(f);const d=f.contentDocument;\
         const pad=new Uint8Array(8<<20),got=await Promise.all([...Array(12).keys()].map(()=>\
           ev(d.createElement('img'),e=>{e.src=url2(png,pad);d.body.append(e)})));\
         function url2(...p){return URL.createObjectURL(new Blob(p,{type:'image/png'}))}\
         log('loaded',got.filter(e=>e==='load').length)",
    );
    assert_eq!(log, ["loaded: 12"]);
}

/// A frame document that runs no script has the URLs of its origin too (an HTML preview).
#[test]
fn a_document_without_a_script_loads_blobs() {
    let log = log_of(
        "const f=document.createElement('iframe'),css=url('p{color:rgb(1,2,3)}','text/css');\
         f.srcdoc=`<link rel=stylesheet href=\"${css}\"><p>x</p><img src=\"${url(png,'image/png')}\">`;\
         log('frame',await ev(f,e=>document.body.append(e)));const d=f.contentDocument;\
         log('image',d.querySelector('img').naturalWidth);\
         log('sheet',f.contentWindow.getComputedStyle(d.querySelector('p')).color)",
    );
    assert_eq!(log, ["frame: load", "image: 1", "sheet: rgb(1, 2, 3)"]);
}

/// The images that nothing shows any more go (`blob_images.rs`). Those that a script still has
/// stay, also after their URLs were revoked: one outside the document, one in it.
#[test]
fn the_images_that_a_script_has_stay_when_others_go() {
    let log = log_of(
        "const kept=new Image(),shown=new Image(),one=new Image();\
         const next=async i=>{const u=url(png,'image/png');const r=await ev(i,e=>e.src=u);URL.revokeObjectURL(u);return r};\
         log('kept',await next(kept));log('shown',await next(shown));document.body.append(shown);\
         let n=0;for(let k=0;k<1100;k++)if(await next(one)==='load')n++;log('loaded',n);\
         const c=document.createElement('canvas').getContext('2d');\
         const alpha=i=>{c.clearRect(0,0,9,9);c.drawImage(i,0,0,9,9);return c.getImageData(4,4,1,1).data[3]>0};\
         for(const [k,i] of Object.entries({kept,shown,one}))log(k,[i.complete,i.naturalWidth,alpha(i)])",
    );
    assert_eq!(
        log,
        [
            "kept: load",
            "shown: load",
            "loaded: 1100",
            "kept: true,1,true",
            "shown: true,1,true",
            "one: true,1,true",
        ]
    );
}
